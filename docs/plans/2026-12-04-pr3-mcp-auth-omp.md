# MCP OAuth tokens handed to omp (stack PR 3, `feat/mcp-auth-omp`) Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** an HTTP MCP server the user logged in to through Overlord (Settings › MCP logins, `overlord mcp-auth login`) works
in every omp session: omp gets the bearer from a new local verb, `overlord mcp-auth token <server>`, which a managed
`Authorization` header in the agent dir's `mcp.json` has it run.

**Architecture:** `overlord mcp-auth token <server>` runs where it is typed (no REST): it finds the server's URL in
`mcp.json`, takes the token from `<agent dir>/mcp-auth.json` through `mcp_auth::refresh` (which renews an expiring token
under the store's `flock`) and prints `Bearer <token>`. A new `mcp_auth::header` module owns the managed header value
`!"${OVERLORD_EXE}" mcp-auth token <server>` and the pass (`follow_logins`) that adds it to each logged-in HTTP server
and removes it from the others, never touching an `Authorization` a person wrote. `omp::ensure_mcp_json`, run at every
omp launch, runs that pass under a new `mcp.json.lock`; the login callback and the logout route run it too, right after
they change `mcp-auth.json`. MCP logins' status reads the managed header as no header.

**Tech Stack:** Rust 2024 (tokio, axum, utoipa, serde_json with `preserve_order`, shlex 2.0.1, rmcp 3.12 `auth` under
`crate::mcp_auth`), cargo-nextest, omp ≥ 19.4.0 (`just test-omp`; facts below checked against omp 19.4.4), React/biome
for one copy change in `web/`.

**Spec:** `docs/specs/2026-12-04-overlordd-architecture-design.md`, decision D5, section 3 "MCP OAuth", Testing item 3,
Docs. Read it with this plan.

## Global Constraints

- D5: "overlordd owns MCP OAuth; omp fetches tokens with a `!overlord mcp-auth token <server>` header command". Rejected:
  "logins only through omp's TUI; writing into omp's `agent.db`".
- `overlord mcp-auth token <server>` "unlike its siblings runs locally: it reads `mcp-auth.json`, refreshes the token
  first when it expired, prints `Bearer <access token>` (the whole header value, since omp uses the command's trimmed
  stdout as is), and exits non-zero when the server has no login."
- "For each `http` server of `mcp.json` that has a login, the managed `mcp.json` carries
  `"headers": {"Authorization": "!${OVERLORD_EXE} mcp-auth token <server>"}`" (quoted here, Deviation 1).
  `${OVERLORD_EXE}` is the absolute path of the overlord executable `omp::ensure` puts in omp's env
  (`OVERLORD_EXE_VAR`).
- "The header is written when the login completes and removed at logout; it is never written for servers without a
  login."
- An `Authorization` header a person wrote in `mcp.json` is never changed or removed (it is also what disables omp's own
  URL-keyed OAuth fallback for that server: omp docs, `mcp-config.md`, "Auth fields").
- overlordd stays the owner of MCP OAuth (Settings → MCP logins, `routes/mcp_auth.rs`, tokens in
  `<agent dir>/mcp-auth.json`); nothing is written into omp's `agent.db`.
- omp stays contained exactly as #874 does it (`PI_CODING_AGENT_DIR` = Overlord's agent dir, `PI_CONFIG_DIR`/
  `PI_NATIVES_DIR` under `<overlord root>/omp`, the forced `--config` overlay, nothing under `~/.omp`); minimum omp
  19.4.0 (`omp::OMP_MIN`).
- Every pull request passes `just check`, `just test` (nextest within `RS_TEST_BUDGET`, then the extensions' bun tests,
  then `packaging/macos/supervise.test.sh`), `just web-gate`, `just test-omp` (real omp).
- README sections whose behaviour changes are updated in this PR (Configure the agent → `mcp.json` and `### omp`;
  Develop and test → `just test-omp`), and `docs/FEATURES.md` "MCP logins". The changelog comes from the conventional
  commits (release-please).
- Commits are conventional (`feat(scope): …`, `test(scope): …`, `docs: …`), each made with `git commit`.
- Run `cargo fmt --all` before each Rust commit; `just check` (`cargo fmt --all --check`, clippy `-D warnings`) is the
  judge of the snippets' formatting.

## Preconditions

This branch sits on PR 2 (`feat/overlord-mcp-http`), on PR 1 (`feat/daemon-hosts-omp`), on
`refactor/remove-native-agent` (#877, head `65bbbd89`). Line numbers below are #877's; PR 1 and PR 2 move some. Every
edit names its symbol: find the symbol, not the line. Task 0 checks each item.

From #877 (read with `git show origin/refactor/remove-native-agent:<path>`):

1. `crates/overlord/src/mcp_auth/` is a public module of the overlord crate (`lib.rs`: `pub mod mcp_auth;`) and
   re-exports (`mcp_auth/mod.rs:10-15`): `HttpServer { name, url, authorized, oauth }`, `McpOAuth`,
   `http_servers(agent_dir: &Path) -> Vec<HttpServer>`, `mcp_config_file`, `now_ms() -> i64`,
   `refresh(store: &AuthStore, url: &str, stale: Option<&str>) -> Result<String, OAuthError>`, `OAuthError` (its
   `Display` of `NeedsLogin` is `needs a login: open Overlord › Settings › MCP logins`), `AuthStore` (`of`, `path`,
   `read`, `get`, `lock`, `update`), `AuthRecord`, `Records = BTreeMap<String, AuthRecord>` (keyed by server URL).
2. `mcp_auth/config.rs`: private `fn server_of(name: &str, entry: &Value) -> Option<HttpServer>` (l.53-78) classifies one
   entry (`enabled: false` → none; `type: "http"` with `url`, or `url` without `type` and without `command`), and computes
   `authorized` as "some header named `authorization` (any case) has a string value".
3. `mcp_auth/oauth.rs::refresh` holds the store's lock (`locked`, an `flock` on `mcp-auth.json.lock`) across its read,
   the token request and the write; it returns the stored token while it is good for another minute
   (`REFRESH_AHEAD_MS`), else refreshes it, and answers `NeedsLogin` without a record or without a refresh token.
4. `crates/overlord/src/omp.rs`: `pub const OVERLORD_EXE_VAR: &str = "OVERLORD_EXE"` (l.66);
   `pub fn ensure(env: &Env, overlord_exe: &str, extensions: bool) -> Result<OmpLaunch, Error>` calls the private
   `fn ensure_mcp_json(env: &Env) -> Result<(), Error>` (l.279-328), which reads `mcp.json` through symlinks, moves
   `servers` to an empty `mcpServers`, inserts the managed `overlord` entry and writes through `write_if_changed`; the
   test module has `env_in(dir: &Path) -> Env`.
5. `crates/overlord/src/cli/mcp_auth.rs`: `status`, `login`, `logout` over REST, registered with
   `registry.add_hidden(<path>, LeafKind::Bare, <help>, <opts>, Handler::async_fn(<fn>))`, `logout`'s call last (its
   result returned). `Output::Raw { out, err, code }` prints each stream as is (`cli/mod.rs:87`). `cli/access.rs`
   classes `"mcp-auth status" | "mcp-auth login" | "mcp-auth logout"` as `Access::Local`; a leaf missing from that table
   fails the registry's build.
6. `crates/overlord/src/api/routes/mcp_auth.rs`: `struct Waiting { name, store, login, port, at }`, `start_login`
   (binds `let env = &call.deps.env;`), `finish` (ends with `exchange_code(…).await.map_err(…)?; Ok(waiting.name)`),
   `callback` (page "Logged in to {name}. You can close this tab."), `logout` (removes the record in `spawn_blocking`),
   `servers` (an `authorized` server is `none`; a stored record is `logged-in`).
7. `crates/overlord/tests/it/api_mcp_auth.rs`: `world()` writes `mcp.json` with `docs`, `open`, `keyed` (its own
   `Authorization: Bearer mine`, same URL as `docs`), `dead`, `slack` (same URL as `docs`, `oauth.callbackPort`),
   `local` (stdio); helpers `states`, `visit`, `pairs`, `post`, `send`, `As::Nobody`.
8. `crates/overlord/tests/it/omp_real.rs`: `FLOOR`, `STEP`, `frame_where`, `names`, `omp_usable`, `contained(&TempDir)
   -> (Env, PathBuf, Reopen)` (env: `PATH`, `HOME`, `OVERLORD_AGENT_DIR`, `OVERLORD_ROOT`,
   `OMP_MCP_STARTUP_TIMEOUT_MS=0`, `OVERLORD_SESSION`, `OVERLORD_KEY`); `overlord_testkit::fake_anthropic::FakeAnthropic`
   (`start`, `write_models_yml`, `messages()`), which answers a turn with text until scripted.
9. `web/src/features/settings/McpLogins.tsx` l.1-7 (header comment) and l.134-137 (the paragraph under the list) say a
   login reaches running agents "at their next request"; no test asserts that copy.

From PR 2 (`docs/plans/2026-12-04-pr2-overlord-mcp-http.md`, Task 2):

10. `omp::managed_entry()` is `{"type": "http", "url": "${OVERLORD_URL}/api/mcp", "headers": {"Authorization":
    "Bearer ${OVERLORD_TOKEN}"}}` and `pub const omp::OVERLORD_SERVER: &str = "overlord"`. To this plan that entry is an
    HTTP server with an `Authorization` of its own: `follow_logins` never touches it.
11. `mcp_auth::http_servers` skips the server named `overlord` (PR 2 wrote that filter against the pre-#877 location
    `routes/mcp_auth.rs::http_servers`; on #877 it belongs in `mcp_auth/config.rs::http_servers`). `api_mcp_auth.rs`'s
    `world()` lists `"overlord": overlord::omp::managed_entry()` first, and `servers_login_through_the_callback_and_logout`
    expects no `overlord` row.
12. `omp_real.rs` gains `RpcOmp`, `start_omp`, `tool_result_text` and imports `axum::http::Method` (PR 2 Task 6); this plan
    adds only names PR 2 does not use, and merges its `use` lines with PR 2's.

From PR 1: nothing beyond what #877 has: every omp launch (the in-process supervisor's, `overlord omp`'s) runs
`omp::ensure`, which runs `ensure_mcp_json`.

## Verified against the code and the real omp

1. **omp 19.4.4 runs the managed header as the spec expects** (checked while planning with the real binary, a throwaway
   HTTP MCP server, `mcp.json` holding `"Authorization": "!\"${OVERLORD_EXE}\" mcp-auth token 'my docs'"` and
   `OVERLORD_EXE=<tmp>/dir with space/overlord`, a script logging its argv):
   - `${OVERLORD_EXE}` is replaced before the command runs (discovery-time expansion, `mcp-config.md`), and the shell
     honours both the double quotes around a path with a space and the single quotes of a name with one: the script got
     exactly `mcp-auth`, `token`, `my docs`.
   - The command runs in the project directory with omp's environment (`OVERLORD_AGENT_DIR` and `PI_CODING_AGENT_DIR`
     were set in it), so `agent_dir(env)` in the verb finds the same agent dir as overlordd.
   - The first request carried `Bearer old-token` and got a 401; omp ran the command again and sent `Bearer new-token`
     on every later request (the command ran exactly twice).
   - A command that exits 1 with no stdout: omp sends the request with no `Authorization` at all, makes no OAuth
     discovery request of its own, and reports `MCP server "<name>" failed to connect: HTTP 401`.
2. **omp docs** (`mcp-config.md`, "Pre-connect env/header resolution"): a `!` value runs "as a shell command in the
   project directory with a 10s timeout and uses trimmed stdout"; successful results are process-cached; HTTP headers'
   commands run again "when the server answers 401/403 — the request is then retried once with the new values"; a
   failed command's header "is omitted" and retried after 30 s. omp reads `mcp.json` at discovery (its start, `/mcp
   reload`); `omp://rpc.md` has no MCP reload, and overlordd sends none.
3. **serde_json** is built with `preserve_order` (root `Cargo.toml:19`), so `Map::remove` is `swap_remove` and reorders
   the user's headers: the pass uses `shift_remove` (serde_json 1.0.154, `map.rs:246`).
4. **`shlex::Quoter::new().allow_nul(true).join([name])`** is the crate's established quoting idiom
   (`swarm/fallback.rs:345`); a plain name (`docs`) comes out bare, `my docs` as `'my docs'`.
5. **The guard** bars a session from the state dir's secrets (`overlord_core::state::SECRET_FILES`: API token, enroll
   token) but not from `<agent dir>/mcp-auth.json`; the new verb gives a session nothing it could not already read
   (Open risks 3).
6. **Help goldens** exist only for visible registry paths (`tests/it/goldens/mod.rs::help_paths`); `mcp-auth` is a
   hidden group, so a hidden leaf under it changes no golden, `usage-no-verb` included (it lists top-level names only).

## Deviations from the spec

1. **The managed value quotes the executable and the server name.** The spec writes
   `!${OVERLORD_EXE} mcp-auth token <server>`; an install under a HOME with a space, or a server named `my docs`, would
   split into several words. The plan writes `!"${OVERLORD_EXE}" mcp-auth token <name quoted by shlex>`
   (`!"${OVERLORD_EXE}" mcp-auth token docs` for `docs`); fact 1 shows omp 19.4.4 runs it, and Task 5 pins it.
2. **A server whose name contains `${` gets no managed header.** omp would replace that text in the header before the
   shell sees it, so the command would name another server. Such a server keeps working with omp's own `/mcp` login.
3. **"Written when the login completes" reaches sessions started afterwards.** omp reads `mcp.json` only at its start
   and resolves the header at connect time; overlordd sends running sessions no reload. A session already running when
   the login completes gets the server at its next start; one already connected with the header keeps getting fresh
   tokens (omp re-runs the command on a 401). The callback page, the Settings copy (`McpLogins.tsx`, which says the
   opposite today) and the README say so.
4. **`mcp.json` follows the logins at every omp launch too**, not only at login and logout: the launch already rewrites
   the file (`ensure_mcp_json`), so a rewrite that failed after a login (logged, not the login's failure), a
   `mcp-auth.json` edited by hand, or a server added to `mcp.json` after its URL's login all heal at the next launch.
   One lock file (`<agent dir>/mcp.json.lock`) serialises those rewrites, so the last to run reflects the last change.
5. **Logins are by URL; headers are by name.** `mcp-auth.json` keys records by server URL, so every HTTP server of
   `mcp.json` at a logged-in URL gets the header (`docs` and `slack` in the route test), and a logout of one removes it
   from all. A disabled server (`enabled: false`) gets none, as `http_servers` lists none. "Has a login" is read as
   Settings › MCP logins reads it (`logged-in`): a record that is renewable or not yet expired
   (`AuthRecord::usable`). An expired record with no refresh token, which Settings shows as `needs-login`, gets no
   header, so the server keeps whatever omp's own `/mcp` login gives it instead of a command bound to fail.
6. **A revoked but unexpired token is printed again.** `refresh` renews only a token within a minute of `expires`; the
   command is one process per run and cannot know the token omp sent was refused. omp re-runs it after a 401; if the
   server revoked a token whose `expires` is ahead, it gets the same token and the server stays failed until a new login
   (or until another process stores a new token, which the command then prints). The spec asks only "refreshes the token
   first when it expired".
7. **`token` answers within 8 s** (`TOKEN_BOUND`): omp gives a header command 10 s, then sends no header.
8. **Testing item 3's "`overlord omp` sees an empty `overlord` server"** is PR 2's behaviour and PR 2 Task 6 already
   adds it to `just test-omp` (`omp_real_sees_an_empty_overlord_server_with_the_api_token`); this plan does not repeat
   it. Task 0 checks the test exists.

## File structure

| File | Responsibility | Task |
|---|---|---|
| `crates/overlord/src/cli/mcp_auth.rs`, `cli/access.rs` | `mcp-auth token <server>`, local | 1 |
| `crates/overlord/tests/it/mcp_auth_token.rs` (new), `tests/it/main.rs` | the verb, run as a process | 1 |
| `crates/overlord/src/mcp_auth/header.rs` (new) | the managed value and the pass that follows the logins | 2 |
| `crates/overlord/src/mcp_auth/config.rs`, `mcp_auth/store.rs`, `mcp_auth/mod.rs`, `api/routes/mcp_auth.rs` (`servers`) | `http_server` shared; `authorized` ignores the managed value; `AuthRecord::usable`, one rule for "logged in" | 2 |
| `crates/overlord/src/omp.rs` | `ensure_mcp_json` public, locked, runs the pass | 3 |
| `crates/overlord/src/api/routes/mcp_auth.rs`, `tests/it/api_mcp_auth.rs`, `openapi.json` | login and logout rewrite `mcp.json` | 4 |
| `crates/overlord/src/cli/omp.rs`, `web/src/features/settings/McpLogins.tsx` | wording | 4 |
| `crates/overlord/tests/it/omp_real.rs` | real omp: bearer through the command, again after a 401; none when it fails | 5 |
| `README.md`, `docs/FEATURES.md`, `justfile` | docs | 6 |

---

### Task 0: check the preconditions (read-only, no commit)

**Files:** none modified.

- [ ] **Step 1: Run the checks**

```bash
git merge-base --is-ancestor 65bbbd89 HEAD && echo base-ok
rg -n 'pub use (config|oauth|store)::' crates/overlord/src/mcp_auth/mod.rs
rg -n 'fn server_of|pub fn http_servers' crates/overlord/src/mcp_auth/config.rs
rg -n 'pub async fn refresh|const REFRESH_AHEAD_MS' crates/overlord/src/mcp_auth/oauth.rs
rg -n 'pub const OVERLORD_EXE_VAR|fn ensure_mcp_json|pub const OVERLORD_SERVER|"Bearer \$\{OVERLORD_TOKEN\}"|MCP_AUTHORIZATION' crates/overlord/src/omp.rs
rg -n '"overlord"|OVERLORD_SERVER' crates/overlord/src/mcp_auth/config.rs crates/overlord/src/api/routes/mcp_auth.rs
rg -n '"mcp-auth (status|login|logout)"' crates/overlord/src/cli/access.rs
rg -n 'omp_real_sees_an_empty_overlord_server_with_the_api_token' crates/overlord/tests/it/omp_real.rs
```

Expected: `base-ok`; the three `pub use` lines; both functions; `refresh` and the constant; `OVERLORD_EXE_VAR`,
`ensure_mcp_json`, `OVERLORD_SERVER` and PR 2's `Bearer ${OVERLORD_TOKEN}` value (literal or through `MCP_AUTHORIZATION`);
a skip of the `overlord` server in whichever file holds `http_servers`' filter; the three access lines; PR 2's test.
If PR 2's `overlord` filter or its `omp_real` test is missing, stop and report: they are PR 2's (Preconditions 10-12).

### Task 1: `overlord mcp-auth token <server>`

**Files:**
- Modify: `crates/overlord/src/cli/mcp_auth.rs` (module doc l.1-4, imports l.6-13, new `TOKEN_BOUND` and `token` after
  `logout`, `register` l.77-101)
- Modify: `crates/overlord/src/cli/access.rs:58-61` (the `mcp-auth` arm)
- Create: `crates/overlord/tests/it/mcp_auth_token.rs`
- Modify: `crates/overlord/tests/it/main.rs` (`mod mcp_auth_token;` after `mod mcp;`, or, if PR 2 deleted `mod mcp;`,
  right before `mod merge_cli;`)

**Interfaces:**
- Consumes: `crate::mcp_auth::{AuthStore, http_servers, refresh}`, `overlord_core::version::agent_dir` (Preconditions 1,
  3).
- Produces: the hidden leaf `mcp-auth token <server>` (`LeafKind::Bare`, `Access::Local`). Success: stdout exactly
  `Bearer <access>` (no newline), stderr empty, exit 0. Refusal: stdout empty, stderr
  `overlord mcp-auth token <server>: <why>\n`, exit 1, where `<why>` is `mcp.json has no HTTP server named "<server>"`,
  the `OAuthError` text (`needs a login: open Overlord › Settings › MCP logins` without a usable login), or
  `no token within 8 s`. Task 2's header runs it; Task 5 runs it through omp.

- [ ] **Step 1: Write the failing tests.** Create `crates/overlord/tests/it/mcp_auth_token.rs`:

```rust
//! `overlord mcp-auth token <server>`, the command omp runs for the `Authorization` header overlord keeps in
//! `mcp.json`, run as the binary: it reads the agent dir's `mcp-auth.json` itself (no overlordd), prints
//! `Bearer <token>`, refreshes an expired token first (once, however many commands ask at the same time), and exits 1
//! saying why when the server has no login or is no HTTP server of `mcp.json`. An in-test token endpoint stands in for
//! the authorization server.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::extract::{Form, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use overlord::mcp_auth::{AuthRecord, AuthStore, now_ms};
use serde_json::json;

/// The token endpoint: each request's form recorded; it answers `fresh`, or refuses every refresh when `refuse`.
#[derive(Debug, Clone, Default)]
struct Tokens {
    requests: Arc<Mutex<Vec<HashMap<String, String>>>>,
    refuse: Arc<Mutex<bool>>,
}

async fn token_endpoint(
    State(t): State<Tokens>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    t.requests.lock().unwrap().push(form);
    if *t.refuse.lock().unwrap() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response();
    }
    Json(json!({
        "access_token": "fresh",
        "token_type": "Bearer",
        "expires_in": 3600,
        "refresh_token": "r2",
    }))
    .into_response()
}

struct Setup {
    dir: tempfile::TempDir,
    agent: PathBuf,
    base: String,
    tokens: Tokens,
}

impl Setup {
    /// An agent dir whose `mcp.json` has the HTTP server `docs` at `<base>/mcp`, a stdio server `local`, a disabled
    /// HTTP server `off`, and no login.
    async fn new() -> Setup {
        let tokens = Tokens::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route("/token", post(token_endpoint))
            .with_state(tokens.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let dir = tempfile::tempdir().unwrap();
        let agent = dir.path().join("agent");
        std::fs::create_dir_all(&agent).unwrap();
        std::fs::write(
            agent.join("mcp.json"),
            json!({"mcpServers": {
                "docs": {"type": "http", "url": format!("{base}/mcp")},
                "local": {"command": "true"},
                "off": {"type": "http", "url": format!("{base}/off"), "enabled": false},
            }})
            .to_string(),
        )
        .unwrap();
        Setup {
            dir,
            agent,
            base,
            tokens,
        }
    }

    fn url(&self) -> String {
        format!("{}/mcp", self.base)
    }

    /// `docs`'s login, its access token expiring `expires_in_ms` from now (negative: expired), renewable with `r1`.
    fn log_in(&self, access: &str, expires_in_ms: i64) {
        let record = AuthRecord {
            access: access.to_owned(),
            refresh: Some("r1".to_owned()),
            expires: Some(now_ms() + expires_in_ms),
            token_url: Some(format!("{}/token", self.base)),
            client_id: Some("c".to_owned()),
            ..AuthRecord::default()
        };
        AuthStore::of(&self.agent)
            .update(|r| r.insert(self.url(), record))
            .unwrap();
    }

    /// `overlord mcp-auth token <server>` with this agent dir and nothing else: (code, stdout, stderr).
    async fn token(&self, server: &str) -> (i32, String, String) {
        let root = self.dir.path().to_path_buf();
        let agent = self.agent.clone();
        let server = server.to_owned();
        let out = tokio::task::spawn_blocking(move || {
            std::process::Command::new(env!("CARGO_BIN_EXE_overlord"))
                .args(["mcp-auth", "token", &server])
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", root.join("home"))
                .env("OVERLORD_STATE_DIR", root.join("state"))
                .env("OVERLORD_AGENT_DIR", agent)
                .output()
                .unwrap()
        })
        .await
        .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }
}

fn access_of(agent: &Path, url: &str) -> String {
    AuthStore::of(agent).get(url).unwrap().unwrap().access
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_token_is_printed_as_the_whole_header_value() {
    let s = Setup::new().await;
    s.log_in("good", 3_600_000);
    let (code, out, err) = s.token("docs").await;
    assert_eq!((code, out.as_str()), (0, "Bearer good"), "{err}");
    assert!(
        s.tokens.requests.lock().unwrap().is_empty(),
        "refreshed a good token"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_token_is_refreshed_first_and_the_new_one_kept() {
    let s = Setup::new().await;
    s.log_in("stale", -1_000);
    let (code, out, err) = s.token("docs").await;
    assert_eq!((code, out.as_str()), (0, "Bearer fresh"), "{err}");
    let requests = s.tokens.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["grant_type"], "refresh_token");
    assert_eq!(requests[0]["refresh_token"], "r1");
    assert_eq!(access_of(&s.agent, &s.url()), "fresh");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_commands_at_once_for_one_expired_token_refresh_it_once() {
    // omp runs one command per server: two servers at one URL ask together. A second refresh would spend the refresh
    // token the first one already rotated.
    let s = Setup::new().await;
    s.log_in("stale", -1_000);
    let (a, b) = tokio::join!(s.token("docs"), s.token("docs"));
    for (code, out, err) in [a, b] {
        assert_eq!((code, out.as_str()), (0, "Bearer fresh"), "{err}");
    }
    assert_eq!(s.tokens.requests.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_login_no_such_http_server_and_a_refused_refresh_exit_1_saying_why() {
    let s = Setup::new().await;
    let (code, out, err) = s.token("docs").await;
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(
        err.starts_with("overlord mcp-auth token docs: needs a login"),
        "{err}"
    );
    for unknown in ["nope", "local", "off"] {
        let (code, out, err) = s.token(unknown).await;
        assert_eq!((code, out.as_str()), (1, ""), "{unknown}");
        assert!(err.contains("mcp.json has no HTTP server named"), "{err}");
    }
    s.log_in("stale", -1_000);
    *s.tokens.refuse.lock().unwrap() = true;
    let (code, out, err) = s.token("docs").await;
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("needs a login"), "{err}");
}

#[test]
fn its_help_names_the_server_and_the_verb_stays_out_of_the_top_level_help() {
    let root = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_overlord"))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root.path().join("home"))
            .env("OVERLORD_STATE_DIR", root.path().join("state"))
            .output()
            .unwrap()
    };
    let help = run(&["mcp-auth", "token", "-h"]);
    let text = String::from_utf8(help.stdout).unwrap();
    assert_eq!(help.status.code(), Some(0), "{text}");
    assert!(text.contains("Usage: overlord mcp-auth token <server>"), "{text}");
    let top = String::from_utf8(run(&["-h"]).stdout).unwrap();
    assert!(!top.contains("mcp-auth"), "{top}");
}
```

  Add `mod mcp_auth_token;` to `crates/overlord/tests/it/main.rs` (place given in **Files**).

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(mcp_auth_token::)'`
Expected: FAIL: every case but the last one gets exit 2 (no leaf `token` under `mcp-auth`); the help case fails on the
exit code. If `Usage: overlord mcp-auth token <server>` differs only in how clap prints a positional (for example
`[OPTIONS] <server>`), compare with `target/debug/overlord mcp-auth login -h` and assert the same shape.

- [ ] **Step 3: Write the verb.** In `crates/overlord/src/cli/mcp_auth.rs`:
  - module doc (l.1-4) becomes:
    ```rust
    //! `overlord mcp-auth`: the MCP servers' OAuth logins. `status`, `login <server>` and `logout <server>` go through
    //! overlordd's `/api/mcp-auth/*` as the client's own token proves it (the tokens live on overlordd's host): `status`
    //! lists each HTTP server of `mcp.json` and where it stands, `login` prints the authorization URL and opens it with
    //! `open` (the browser comes back to overlordd, which stores the tokens), `logout` forgets the server's tokens.
    //! `token <server>` runs where it is typed, on overlordd's host: omp runs it for the `Authorization` header overlord
    //! keeps in `mcp.json` for a logged-in server (`crate::mcp_auth::token_header`), and it prints
    //! `Bearer <access token>` from `mcp-auth.json`, refreshed first when it expires within a minute.
    ```
  - imports: add `use std::time::Duration;` above the `overlord_core` lines, `use overlord_core::version::agent_dir;`
    among them, and `use crate::mcp_auth::{AuthStore, http_servers, refresh};` after `use crate::client::endpoint;`.
  - after `logout`, add:

```rust
/// How long `token` may take: omp waits 10 s for a header command, then connects without the header.
const TOKEN_BOUND: Duration = Duration::from_secs(8);

/// `mcp-auth token <server>`: `Bearer <access token>` from the agent dir's `mcp-auth.json`, refreshed first when it
/// expires within a minute (`mcp_auth::refresh`, under the store's lock, so concurrent commands refresh once); exit 1
/// saying why when `mcp.json` has no such HTTP server, the server has no usable login, or no token came within
/// [`TOKEN_BOUND`].
async fn token(ctx: Ctx) -> Result<Output, Error> {
    let name = ctx.required("server")?.to_owned();
    let refused = |why: String| Output::Raw {
        out: String::new(),
        err: format!("overlord mcp-auth token {name}: {why}\n"),
        code: 1,
    };
    let agent = agent_dir(&ctx.env);
    let Some(url) = http_servers(&agent)
        .into_iter()
        .find(|server| server.name == name)
        .map(|server| server.url)
    else {
        return Ok(refused(format!("mcp.json has no HTTP server named {name:?}")));
    };
    let store = AuthStore::of(&agent);
    Ok(
        match tokio::time::timeout(TOKEN_BOUND, refresh(&store, &url, None)).await {
            Ok(Ok(access)) => Output::Raw {
                out: format!("Bearer {access}"),
                err: String::new(),
                code: 0,
            },
            Ok(Err(e)) => refused(e.to_string()),
            Err(_) => refused(format!("no token within {} s", TOKEN_BOUND.as_secs())),
        },
    )
}
```

  - in `register`, insert before the final `registry.add_hidden("mcp-auth logout", …)` (which stays last and returned):

```rust
    registry.add_hidden(
        "mcp-auth token",
        LeafKind::Bare,
        "print an MCP server's OAuth bearer from this host's mcp-auth.json, `Bearer <token>`, refreshed first when it expired; exit 1 without a login (what omp runs for the Authorization header overlord writes in mcp.json)",
        named(),
        Handler::async_fn(token),
    )?;
```

  In `crates/overlord/src/cli/access.rs`, the `mcp-auth` arm (l.58-61) becomes:

```rust
        // They ask overlordd, which holds the MCP OAuth tokens, as the client's own token proves it; `token` reads them
        // on this host, for the omp beside it.
        | "mcp-auth status"
        | "mcp-auth login"
        | "mcp-auth logout"
        | "mcp-auth token" => Access::Local,
```

- [ ] **Step 4: Run the tests**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(mcp_auth_token::) | test(cli::) | test(goldens::)'`
Expected: PASS (the registry builds because `access.rs` classes the leaf; no golden changes: Verified fact 6).

- [ ] **Step 5: Commit**

```bash
cargo fmt --all
git add crates/overlord/src/cli/mcp_auth.rs crates/overlord/src/cli/access.rs crates/overlord/tests/it/mcp_auth_token.rs crates/overlord/tests/it/main.rs
git commit -m "feat(mcp-auth): overlord mcp-auth token prints a server's bearer from mcp-auth.json"
```

### Task 2: the managed header and the pass that follows the logins

**Files:**
- Create: `crates/overlord/src/mcp_auth/header.rs`
- Modify: `crates/overlord/src/mcp_auth/config.rs` (imports l.6-8, `HttpServer.authorized`'s doc l.23, `http_servers`
  l.48, `server_of` l.52-78 replaced by `http_server`, tests)
- Modify: `crates/overlord/src/mcp_auth/store.rs` (`impl AuthRecord`, new, after the struct)
- Modify: `crates/overlord/src/api/routes/mcp_auth.rs:253-255` (`servers`' guard on a stored record)
- Modify: `crates/overlord/src/mcp_auth/mod.rs` (module doc, `mod header;`, re-exports)

**Interfaces:**
- Consumes: `crate::omp::OVERLORD_EXE_VAR` (Precondition 4), `Records` (Precondition 1).
- Produces (Tasks 3, 4 and 5 use them, through `crate::mcp_auth::…` / `overlord::mcp_auth::…`):
  - `pub fn token_header(server: &str) -> Option<String>`: `Some("!\"${OVERLORD_EXE}\" mcp-auth token <server quoted by
    shlex>")`; `None` when `server` contains `${`.
  - `pub fn is_token_header(value: &str) -> bool`: whether `value` starts with `!"${OVERLORD_EXE}" mcp-auth token `.
  - `pub fn AuthRecord::usable(&self, now: i64) -> bool`: `refresh.is_some() || expires.is_none_or(|e| e > now)`, the
    rule by which Settings › MCP logins already calls a record `logged-in` (`routes/mcp_auth.rs::servers`, which now
    calls it).
  - `pub fn follow_logins(servers: &mut serde_json::Map<String, Value>, logins: &Records, now: i64)`: over
    `mcpServers`' entries. For an entry whose `Authorization` (any case) is not managed: nothing. Otherwise, when the
    entry is an HTTP server (`http_server`) whose `url` has a record in `logins` that is `usable(now)`, and
    `token_header(name)` is `Some`: its `Authorization` is set to that value (under the key already written, else
    `Authorization`; `headers` created when absent). Else a managed `Authorization` is removed (`shift_remove`), and
    `headers` with it when that empties it.
  - `pub(super) fn config::http_server(name: &str, entry: &Map<String, Value>) -> Option<HttpServer>`: one entry's
    classification, `server_of`'s, taking the object.
  - `HttpServer.authorized`: true only for a string `Authorization` that `is_token_header` rejects.

- [ ] **Step 1: Write the failing tests.** Create `crates/overlord/src/mcp_auth/header.rs` with only its tests for now
  (the implementation comes in Step 3, above them):

```rust
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::{follow_logins, is_token_header, token_header};
    use crate::mcp_auth::{AuthRecord, Records};

    const NOW: i64 = 1_000_000;

    fn logged_in(urls: &[&str]) -> Records {
        urls.iter()
            .map(|url| {
                (
                    (*url).to_owned(),
                    AuthRecord {
                        access: "a".to_owned(),
                        ..AuthRecord::default()
                    },
                )
            })
            .collect()
    }

    fn servers(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn the_value_runs_the_overlord_executable_omp_was_given_with_the_name_quoted() {
        assert_eq!(
            token_header("docs").unwrap(),
            "!\"${OVERLORD_EXE}\" mcp-auth token docs"
        );
        let spaced = token_header("my docs").unwrap();
        assert_eq!(
            shlex::split(spaced.strip_prefix('!').unwrap()).unwrap(),
            ["${OVERLORD_EXE}", "mcp-auth", "token", "my docs"]
        );
        // omp would replace a `${…}` of the name before the shell runs the command.
        assert_eq!(token_header("a${HOME}"), None);
        assert!(is_token_header(&token_header("docs").unwrap()));
        assert!(is_token_header(&spaced));
        assert!(!is_token_header("Bearer ${OVERLORD_TOKEN}"));
        assert!(!is_token_header("!printf 'Bearer %s' \"$TOKEN\""));
    }

    #[test]
    fn a_logged_in_http_server_gets_the_header_and_loses_it_with_its_login() {
        let mut s = servers(json!({
            "docs": {"type": "http", "url": "https://docs.example/mcp"},
            "twin": {"url": "https://docs.example/mcp", "headers": {"X-Team": "a"}},
            "anon": {"type": "http", "url": "https://anon.example/mcp"},
            "off": {"type": "http", "url": "https://docs.example/mcp", "enabled": false},
            "local": {"command": "true", "url": "https://docs.example/mcp"},
            "sse": {"type": "sse", "url": "https://docs.example/mcp"},
            "a${HOME}": {"url": "https://docs.example/mcp"},
        }));
        follow_logins(&mut s, &logged_in(&["https://docs.example/mcp"]), NOW);
        assert_eq!(
            s["docs"]["headers"],
            json!({"Authorization": "!\"${OVERLORD_EXE}\" mcp-auth token docs"})
        );
        // Servers at one URL share its login; other headers stay.
        assert_eq!(
            s["twin"]["headers"],
            json!({"X-Team": "a", "Authorization": "!\"${OVERLORD_EXE}\" mcp-auth token twin"})
        );
        for none in ["anon", "off", "local", "sse", "a${HOME}"] {
            assert_eq!(s[none].get("headers"), None, "{none}");
        }
        let once = s.clone();
        follow_logins(&mut s, &logged_in(&["https://docs.example/mcp"]), NOW);
        assert_eq!(s, once, "a second pass changed what the first wrote");

        follow_logins(&mut s, &Records::new(), NOW);
        assert_eq!(s["docs"].get("headers"), None);
        assert_eq!(s["twin"]["headers"], json!({"X-Team": "a"}));
    }

    #[test]
    fn an_authorization_a_person_wrote_is_never_touched() {
        let mut s = servers(json!({
            "mine": {"type": "http", "url": "https://mine.example/mcp", "headers": {"authorization": "Bearer mine"}},
            "cmd": {"type": "http", "url": "https://mine.example/mcp", "headers": {"Authorization": "!op read x"}},
            "odd": {"type": "http", "url": "https://mine.example/mcp", "headers": {"Authorization": 7}},
            "overlord": {"type": "http", "url": "${OVERLORD_URL}/api/mcp", "headers": {"Authorization": "Bearer ${OVERLORD_TOKEN}"}},
        }));
        let before = s.clone();
        follow_logins(
            &mut s,
            &logged_in(&["https://mine.example/mcp", "${OVERLORD_URL}/api/mcp"]),
            NOW,
        );
        assert_eq!(s, before);
        follow_logins(&mut s, &Records::new(), NOW);
        assert_eq!(s, before);
    }

    #[test]
    fn a_managed_header_under_another_case_is_kept_under_it_and_removed_from_it() {
        let managed = token_header("docs").unwrap();
        let mut s = servers(json!({
            "docs": {"type": "http", "url": "https://docs.example/mcp", "headers": {"authorization": managed}},
        }));
        follow_logins(&mut s, &logged_in(&["https://docs.example/mcp"]), NOW);
        assert_eq!(s["docs"]["headers"], json!({"authorization": managed}));
        follow_logins(&mut s, &Records::new(), NOW);
        assert_eq!(s["docs"].get("headers"), None);
    }

    #[test]
    fn a_login_settings_reads_as_needing_a_new_one_gets_no_header() {
        // Expired with no refresh token: Settings shows `needs-login`, and the command could only fail.
        let record = |expires: i64, refresh: Option<&str>| AuthRecord {
            access: "a".to_owned(),
            expires: Some(expires),
            refresh: refresh.map(str::to_owned),
            ..AuthRecord::default()
        };
        let mut s = servers(json!({
            "dead": {"type": "http", "url": "https://dead.example/mcp"},
            "renewable": {"type": "http", "url": "https://renewable.example/mcp"},
            "good": {"type": "http", "url": "https://good.example/mcp"},
        }));
        let logins = Records::from([
            ("https://dead.example/mcp".to_owned(), record(NOW - 1, None)),
            ("https://renewable.example/mcp".to_owned(), record(NOW - 1, Some("r"))),
            ("https://good.example/mcp".to_owned(), record(NOW + 1, None)),
        ]);
        follow_logins(&mut s, &logins, NOW);
        assert_eq!(s["dead"].get("headers"), None);
        assert!(s["renewable"]["headers"]["Authorization"].is_string());
        assert!(s["good"]["headers"]["Authorization"].is_string());
    }
}
```

  In `crates/overlord/src/mcp_auth/config.rs`'s test module add (it writes the managed value literally):

```rust
    #[test]
    fn the_managed_token_header_is_no_authorization_of_the_entrys_own() {
        let servers = load(
            &json!({"mcpServers": {
                "managed": {"type": "http", "url": "http://m", "headers": {"Authorization": "!\"${OVERLORD_EXE}\" mcp-auth token managed"}},
                "theirs": {"type": "http", "url": "http://t", "headers": {"Authorization": "!op read secret"}},
            }})
            .to_string(),
        );
        assert_eq!(
            servers.iter().map(|s| (s.name.as_str(), s.authorized)).collect::<Vec<_>>(),
            [("managed", false), ("theirs", true)]
        );
    }
```

  and add `mod header;` to `crates/overlord/src/mcp_auth/mod.rs` (after `mod config;`) so the tests compile.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run --locked -p overlord --lib -E 'test(mcp_auth::)'`
Expected: does not compile (`follow_logins`, `is_token_header`, `token_header` not found in `header`).

- [ ] **Step 3: Write the module.** Put above the tests of `crates/overlord/src/mcp_auth/header.rs`:

```rust
//! The `Authorization` header overlord keeps in `mcp.json` for each HTTP server it holds an MCP OAuth login for. omp
//! runs a header value starting with `!` as a shell command before it connects, and again when the server answers
//! 401/403, and sends the command's trimmed stdout as the value; the managed value is therefore the command printing
//! `Bearer <token>`: `overlord mcp-auth token <server>` (`crate::cli::mcp_auth`), which reads `mcp-auth.json`.
//! [`follow_logins`] gives the header to each server with a login and takes it from each without one; an
//! `Authorization` a person wrote is never touched.

use serde_json::{Map, Value};

use super::config::http_server;
use super::store::Records;
use crate::omp::OVERLORD_EXE_VAR;

/// What a managed value starts with: `!` (omp runs the rest as a shell command), then the overlord executable as
/// `${OVERLORD_EXE}`, which omp replaces from its environment ([`crate::omp::ensure`] sets it) when it reads
/// `mcp.json`, before it runs the command; double-quoted, so an install path with a space stays one word.
fn prefix() -> String {
    format!("!\"${{{OVERLORD_EXE_VAR}}}\" mcp-auth token ")
}

/// The managed `Authorization` value of the server `server`: the command printing its bearer, the name quoted for the
/// shell. `None` for a name holding `${`, which omp would replace before the shell sees it.
pub fn token_header(server: &str) -> Option<String> {
    if server.contains("${") {
        return None;
    }
    // `allow_nul`: the one refusal `Quoter` has is off.
    let name = shlex::Quoter::new().allow_nul(true).join([server]).ok()?;
    Some(format!("{}{name}", prefix()))
}

/// Whether `value` is a managed `Authorization` ([`token_header`]) rather than one a person wrote.
pub fn is_token_header(value: &str) -> bool {
    value.starts_with(&prefix())
}

/// Where an `mcp.json` entry stands on `Authorization`.
enum Authorization {
    /// It sends none.
    Absent,
    /// It sends the managed one, under this key as written (header names are case-insensitive).
    Managed(String),
    /// It sends one a person wrote, or one that is no string.
    Theirs,
}

fn authorization_of(entry: &Map<String, Value>) -> Authorization {
    let Some(headers) = entry.get("headers").and_then(Value::as_object) else {
        return Authorization::Absent;
    };
    match headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("authorization"))
    {
        None => Authorization::Absent,
        Some((key, Value::String(value))) if is_token_header(value) => {
            Authorization::Managed(key.clone())
        }
        Some(_) => Authorization::Theirs,
    }
}

/// Each entry of `servers` (`mcp.json`'s `mcpServers`) given the managed `Authorization` while it is an HTTP server
/// whose URL has a login in `logins` that is usable at `now` ([`AuthRecord::usable`](super::AuthRecord::usable)), and rid
/// of it otherwise (its `headers` too when that empties them). An entry sending an `Authorization` of a person's is left
/// as it is, login or not.
pub fn follow_logins(servers: &mut Map<String, Value>, logins: &Records, now: i64) {
    for (name, entry) in servers.iter_mut() {
        let Some(entry) = entry.as_object_mut() else {
            continue;
        };
        let managed = match authorization_of(entry) {
            Authorization::Theirs => continue,
            Authorization::Absent => None,
            Authorization::Managed(key) => Some(key),
        };
        let wanted = http_server(name, entry)
            .filter(|server| logins.get(&server.url).is_some_and(|login| login.usable(now)))
            .and_then(|_| token_header(name));
        match (wanted, managed) {
            (Some(value), key) => {
                let headers = entry
                    .entry("headers")
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(headers) = headers.as_object_mut() {
                    headers.insert(
                        key.unwrap_or_else(|| "Authorization".to_owned()),
                        Value::String(value),
                    );
                }
            }
            (None, Some(key)) => {
                let emptied = entry
                    .get_mut("headers")
                    .and_then(Value::as_object_mut)
                    .is_some_and(|headers| {
                        headers.shift_remove(&key);
                        headers.is_empty()
                    });
                if emptied {
                    entry.shift_remove("headers");
                }
            }
            (None, None) => {}
        }
    }
}
```

  In `crates/overlord/src/mcp_auth/config.rs`:
  - imports: `use serde_json::{Map, Value};` stays; add `use super::header::is_token_header;`.
  - `HttpServer.authorized`'s doc becomes `/// Whether the entry sends an \`Authorization\` header a person wrote (not
    the managed \`mcp-auth token\` command), so it needs no login.`
  - in `http_servers`, `.filter_map(|(name, entry)| server_of(name, entry))` becomes
    `.filter_map(|(name, entry)| http_server(name, entry.as_object()?))`.
  - replace `server_of` (l.52-78) with:

```rust
/// One entry of `mcpServers`: `None` when disabled or not an HTTP server.
pub(super) fn http_server(name: &str, entry: &Map<String, Value>) -> Option<HttpServer> {
    if entry.get("enabled").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let kind = entry.get("type").and_then(Value::as_str);
    let command = entry.get("command").and_then(Value::as_str);
    let url = entry.get("url").and_then(Value::as_str);
    let ((Some("http"), _, Some(url)) | (None, None, Some(url))) = (kind, command, url) else {
        return None;
    };
    let authorized = entry
        .get("headers")
        .and_then(Value::as_object)
        .is_some_and(|headers| {
            headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("authorization")
                    && value.as_str().is_some_and(|value| !is_token_header(value))
            })
        });
    Some(HttpServer {
        name: name.to_owned(),
        url: url.to_owned(),
        authorized,
        oauth: entry.get("oauth").and_then(Value::as_object).map(oauth_of),
    })
}
```

  In `crates/overlord/src/mcp_auth/store.rs`, after `pub struct AuthRecord { … }`:

```rust
impl AuthRecord {
    /// Whether this login still gives a token at `now` (epoch milliseconds): renewable, or not expired. What Settings ›
    /// MCP logins shows as `logged-in`, and what gets the managed header in `mcp.json`.
    pub fn usable(&self, now: i64) -> bool {
        self.refresh.is_some() || self.expires.is_none_or(|expires| expires > now)
    }
}
```

  In `crates/overlord/src/api/routes/mcp_auth.rs::servers`, the arm guard
  `Some(record) if record.refresh.is_some() || record.expires.is_none_or(|e| e > now) =>` becomes
  `Some(record) if record.usable(now) =>` (same rule, one place).

  In `crates/overlord/src/mcp_auth/mod.rs`: the module doc's last sentence becomes "`/api/mcp-auth/*` and
  `overlord mcp-auth` are its two surfaces; [`follow_logins`] keeps, in `mcp.json`, the `Authorization` header through
  which omp gets each logged-in server's token from `overlord mcp-auth token`.", and add
  `pub use header::{follow_logins, is_token_header, token_header};` after the `pub use config::…` line.

- [ ] **Step 4: Run the tests**

Run: `cargo nextest run --locked -p overlord --lib -E 'test(mcp_auth::)'` then
`cargo nextest run --locked -p overlord --test it -E 'test(api_mcp_auth::)'`
Expected: PASS, `config::tests` included (their `authorized` cases are unchanged: none uses the managed value), and the
route tests unchanged by the `usable` refactor.

- [ ] **Step 5: Commit**

```bash
cargo fmt --all
git add crates/overlord/src/mcp_auth/header.rs crates/overlord/src/mcp_auth/config.rs crates/overlord/src/mcp_auth/store.rs crates/overlord/src/mcp_auth/mod.rs crates/overlord/src/api/routes/mcp_auth.rs
git commit -m "feat(mcp-auth): the Authorization header that has omp run mcp-auth token, following the logins"
```

### Task 3: every omp launch writes the headers (`omp::ensure_mcp_json`)

**Files:**
- Modify: `crates/overlord/src/omp.rs` (module doc l.1-7, imports l.17-19, `ensure_mcp_json` l.277-328 made `pub`, a new
  `lock_rewrites`, tests)

**Interfaces:**
- Consumes: Task 2 (`crate::mcp_auth::{AuthStore, follow_logins, now_ms}`), `overlord_core::state::open_lock_file`.
- Produces: `pub fn crate::omp::ensure_mcp_json(env: &Env) -> Result<(), Error>` (was private; same behaviour plus the
  headers), holding an `flock` on `<agent dir>/mcp.json.lock` from before it reads `mcp.json` until after it wrote it.
  An unreadable `mcp-auth.json` leaves every header as it is and is no error. Task 4's routes call it.

- [ ] **Step 1: Write the failing tests.** Append to `crates/overlord/src/omp.rs`'s `mod tests` (it already has
  `use super::*;`, `serde_json::{Value, json}` and `env_in`):

```rust
    fn log_in(agent: &Path, url: &str) {
        crate::mcp_auth::AuthStore::of(agent)
            .update(|records| {
                records.insert(
                    url.to_owned(),
                    crate::mcp_auth::AuthRecord {
                        access: "a".to_owned(),
                        ..Default::default()
                    },
                )
            })
            .unwrap();
    }

    fn mcp_servers(file: &Path) -> Value {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        v["mcpServers"].clone()
    }

    #[test]
    fn each_launch_gives_a_logged_in_http_server_the_token_command_and_takes_it_back_after_the_logout() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let agent = dir.path().join("agent");
        std::fs::create_dir_all(&agent).unwrap();
        let file = agent.join("mcp.json");
        std::fs::write(
            &file,
            json!({"mcpServers": {
                "docs": {"type": "http", "url": "https://docs.example/mcp"},
                "mine": {"type": "http", "url": "https://docs.example/mcp", "headers": {"Authorization": "Bearer mine"}},
                "anon": {"type": "http", "url": "https://anon.example/mcp"},
            }})
            .to_string(),
        )
        .unwrap();
        log_in(&agent, "https://docs.example/mcp");

        ensure(&env, "/bin/overlord", false).unwrap();
        let s = mcp_servers(&file);
        assert_eq!(
            s["docs"]["headers"],
            json!({"Authorization": crate::mcp_auth::token_header("docs").unwrap()})
        );
        assert_eq!(s["mine"]["headers"], json!({"Authorization": "Bearer mine"}));
        assert_eq!(s["anon"].get("headers"), None);
        assert_eq!(s["overlord"], managed_entry());
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        ensure(&env, "/bin/overlord", false).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            before,
            "rewritten although unchanged"
        );

        crate::mcp_auth::AuthStore::of(&agent)
            .update(|records| records.clear())
            .unwrap();
        ensure_mcp_json(&env).unwrap();
        let s = mcp_servers(&file);
        assert_eq!(s["docs"].get("headers"), None);
        assert_eq!(s["mine"]["headers"], json!({"Authorization": "Bearer mine"}));
    }

    #[test]
    fn an_unreadable_mcp_auth_json_leaves_the_headers_as_they_are_and_the_launch_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let agent = dir.path().join("agent");
        std::fs::create_dir_all(&agent).unwrap();
        let file = agent.join("mcp.json");
        std::fs::write(
            &file,
            json!({"mcpServers": {"docs": {"type": "http", "url": "https://docs.example/mcp"}}}).to_string(),
        )
        .unwrap();
        log_in(&agent, "https://docs.example/mcp");
        ensure_mcp_json(&env).unwrap();
        std::fs::write(agent.join("mcp-auth.json"), "{not json").unwrap();
        ensure(&env, "/bin/overlord", false).unwrap();
        assert_eq!(
            mcp_servers(&file)["docs"]["headers"]["Authorization"],
            json!(crate::mcp_auth::token_header("docs").unwrap())
        );
    }

    #[test]
    fn a_rewrite_waits_for_the_one_holding_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let held = overlord_core::state::open_lock_file(&dir.path().join("agent/mcp.json.lock")).unwrap();
        held.lock().unwrap();
        let rewrite = std::thread::spawn(move || ensure_mcp_json(&env));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!rewrite.is_finished(), "rewrote mcp.json under another holder's lock");
        drop(held);
        rewrite.join().unwrap().unwrap();
        assert!(dir.path().join("agent/mcp.json").is_file());
    }
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo nextest run --locked -p overlord --lib -E 'test(omp::tests)'`
Expected: FAIL: the first two (no `headers` on `docs`), the third (`ensure_mcp_json` finishes while the lock is held).

- [ ] **Step 3: Implement.** In `crates/overlord/src/omp.rs`:
  - module doc: after "…written there at each launch." insert "Each HTTP server of `mcp.json` with an MCP OAuth login in
    `mcp-auth.json` gets an `Authorization` header running `overlord mcp-auth token` (`crate::mcp_auth::follow_logins`),
    written at each launch and after each login and logout."
  - imports: `use overlord_core::state::open_lock_file;` beside the `overlord_core::version` line, and
    `use crate::mcp_auth::{AuthStore, follow_logins, now_ms};` after the `serde_json` line.
  - add before `ensure_mcp_json`:

```rust
/// The lock every rewrite of `mcp.json` holds, until the returned file drops: launches, logins and logouts each rewrite
/// it from the logins they read, so the last to run has read the last change.
fn lock_rewrites(agent: &Path) -> Result<std::fs::File, Error> {
    let path = agent.join("mcp.json.lock");
    let file = open_lock_file(&path)?;
    file.lock().map_err(|e| io_error(&path, &e))?;
    Ok(file)
}
```

  - `ensure_mcp_json`: its doc gains, at the end, "Each HTTP server's `Authorization` follows its MCP OAuth login
    ([`follow_logins`]); an unreadable `mcp-auth.json` leaves the headers as they are. Run at each omp launch and after a
    login or logout (`api::routes::mcp_auth`), one at a time ([`lock_rewrites`])."; `fn ensure_mcp_json` becomes
    `pub fn ensure_mcp_json`; its first line `let link = agent_dir(env).join("mcp.json");` becomes

```rust
    let agent = agent_dir(env);
    let _alone = lock_rewrites(&agent)?;
    let link = agent.join("mcp.json");
```

  and the statement that inserts the managed entry (PR 2 left it as
  `root.entry("mcpServers").or_insert_with(…).as_object_mut().ok_or_else(refused)?.insert(OVERLORD_SERVER.to_owned(), managed_entry());`)
  becomes, keeping PR 2's key expression:

```rust
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(refused)?;
    servers.insert(OVERLORD_SERVER.to_owned(), managed_entry());
    if let Ok(logins) = AuthStore::of(&agent).read() {
        follow_logins(servers, &logins, now_ms());
    }
```

- [ ] **Step 4: Run the tests**

Run: `cargo nextest run --locked -p overlord --lib -E 'test(omp::tests) | test(mcp_auth::)'` then
`cargo nextest run --locked -p overlord --test it -E 'test(omp_contained::) | test(omp_cli::) | test(backup)'`
Expected: PASS: the existing `mcp_json_gains_the_managed_overlord_entry_keeps_the_others_and_its_mode` and the symlink
tests too (no login: no header; a second `ensure` still writes nothing). `backup` is run because the agent dir now holds
`mcp.json.lock` beside `mcp-auth.json.lock`.

- [ ] **Step 5: Commit**

```bash
cargo fmt --all
git add crates/overlord/src/omp.rs
git commit -m "feat(omp): each launch gives a logged-in MCP server the mcp-auth token header"
```

### Task 4: a login and a logout rewrite `mcp.json`; the wording follows

**Files:**
- Modify: `crates/overlord/src/api/routes/mcp_auth.rs` (module doc l.1-6, `Waiting` l.62-69, the utoipa docs of
  `mcp_servers` l.141, `mcp_callback` l.183, `mcp_logout` l.202, `servers`' doc l.230-231, `start_login` l.321-330,
  `callback` l.409-417, `finish` l.432-441, `logout` l.465-473, a new `rewrite_mcp_json`)
- Modify: `crates/overlord/tests/it/api_mcp_auth.rs` (two helpers, one test, one assertion)
- Modify: `crates/overlord/src/cli/omp.rs:1-3` (module doc)
- Modify: `web/src/features/settings/McpLogins.tsx:1-7` and `:134-137`
- Regenerate: `openapi.json`

**Interfaces:**
- Consumes: Task 3 (`crate::omp::ensure_mcp_json`), Task 2 (`overlord::mcp_auth::token_header`; `servers` reads the
  managed header as no `Authorization` of the entry's through `HttpServer.authorized`).
- Produces: after a callback that stored tokens, and after every `POST /api/mcp-auth/logout` (record removed or not),
  `mcp.json` has been rewritten before the answer is sent; a failed rewrite is a `warn` log line, never the answer's
  failure. No route, status code or schema changes; `openapi.json` changes in three summaries only.

- [ ] **Step 1: Write the failing test.** In `crates/overlord/tests/it/api_mcp_auth.rs`, add after `pairs`:

```rust
/// A whole login of `server`: started, the browser's visit, the callback, which must succeed.
async fn log_in(w: &World, server: &str) {
    let started = post(&w.app, "/api/mcp-auth/login", &json!({"server": server})).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.text);
    let back = visit(started.json()["url"].as_str().unwrap()).await;
    let callback = format!("{}?{}", back.path(), back.query().unwrap());
    let done = send(&w.app, Method::GET, &callback, &As::Nobody, None).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
}

/// The agent dir's `mcp.json` servers.
fn mcp_servers(w: &World) -> Value {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(w.agent.join("mcp.json")).unwrap()).unwrap();
    v["mcpServers"].clone()
}
```

  and the test:

```rust
#[tokio::test]
async fn a_login_writes_the_token_command_into_mcp_json_and_a_logout_takes_it_out() {
    let w = world().await;
    log_in(&w, "docs").await;
    let servers = mcp_servers(&w);
    // `docs` and `slack` share the login's URL; `keyed` sends its own header there and keeps it.
    for name in ["docs", "slack"] {
        assert_eq!(
            servers[name]["headers"]["Authorization"],
            json!(mcp_auth::token_header(name).unwrap()),
            "{name}"
        );
    }
    assert_eq!(servers["keyed"]["headers"], json!({"Authorization": "Bearer mine"}));
    assert_eq!(servers["open"].get("headers"), None);
    // The managed header is no login of the entry's own: both read logged in; `keyed` needs none.
    let states = states(&w.app).await;
    for (name, state) in [("docs", "logged-in"), ("slack", "logged-in"), ("keyed", "none")] {
        assert!(
            states.contains(&(name.to_owned(), state.to_owned())),
            "{name} {state}: {states:?}"
        );
    }

    let gone = post(&w.app, "/api/mcp-auth/logout", &json!({"server": "docs"})).await;
    assert_eq!(gone.status, StatusCode::OK, "{}", gone.text);
    let servers = mcp_servers(&w);
    assert_eq!(servers["docs"].get("headers"), None);
    assert_eq!(servers["slack"].get("headers"), None);
    assert_eq!(servers["keyed"]["headers"], json!({"Authorization": "Bearer mine"}));
}
```

  In `servers_login_through_the_callback_and_logout`, after `assert!(done.text.contains("Logged in to docs"), …);` add
  `assert!(done.text.contains("Sessions started from now on use it"), "{}", done.text);`.

- [ ] **Step 2: Run it to see it fail**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(api_mcp_auth::)'`
Expected: FAIL: `a_login_writes_…` (`servers["docs"]["headers"]["Authorization"]` is null: nothing rewrites `mcp.json`
at a login) and `servers_login_…` (the page lacks the new sentence).

- [ ] **Step 3: Implement.** In `crates/overlord/src/api/routes/mcp_auth.rs`:
  - module doc: its last sentence "The tokens go to `<agent dir>/mcp-auth.json`." becomes "The tokens go to
    `<agent dir>/mcp-auth.json`; a login or a logout then rewrites the agent dir's `mcp.json`
    (`crate::omp::ensure_mcp_json`), whose managed `Authorization` header has omp run `overlord mcp-auth token <server>`
    for each logged-in server: sessions started from then on use it."
  - `struct Waiting`: add, after `port`,

```rust
    /// The environment the login started in: whose `mcp.json` its completion rewrites.
    env: Env,
```

    and in `start_login`'s `Waiting { … }` literal add `env: env.clone(),`.
  - add after `server_of`:

```rust
/// The agent dir's `mcp.json` rewritten so each server's managed `Authorization` follows the logins. A failure is a log
/// line, not the login's or the logout's: every omp launch writes the file again.
async fn rewrite_mcp_json(env: Env) {
    match tokio::task::spawn_blocking(move || crate::omp::ensure_mcp_json(&env)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!("mcp.json not rewritten after an MCP login change: {e}"),
        Err(e) => tracing::warn!("mcp.json not rewritten after an MCP login change: {e}"),
    }
}
```

  - `finish`: the tail `.map_err(|e| format!("{}: {e}", waiting.name))?;` + `Ok(waiting.name)` becomes

```rust
    .map_err(|e| format!("{}: {e}", waiting.name))?;
    rewrite_mcp_json(waiting.env).await;
    Ok(waiting.name)
```

    (`waiting.env` moves out alone; `Waiting` has no `Drop`, so `waiting.name` stays usable).
  - `callback`'s success text becomes
    `"Logged in to {name}. Sessions started from now on use it; a running session keeps what it connected with until it restarts. You can close this tab."`.
  - `logout`: between the `let removed = …??;` statement and `ok(json!(…))` add
    `rewrite_mcp_json(call.deps.env.clone()).await;`.
  - utoipa summaries (each is the first doc line of its handler):
    - `mcp_servers`: "…no login needed (an entry sending its own Authorization, or a server answering without one)…"
      → "…no login needed (an entry sending an Authorization of its own, or a server answering without one)…".
    - `mcp_callback`: "…its code exchanged and the tokens stored in the agent dir's mcp-auth.json. Open to any caller:
      the state is the proof" → "…its code exchanged, the tokens stored in the agent dir's mcp-auth.json, and mcp.json
      given the Authorization header that has omp fetch them (overlord mcp-auth token) in the sessions started
      afterwards. Open to any caller: the state is the proof".
    - `mcp_logout`: "Forget a server's MCP OAuth login: its record removed from mcp-auth.json" → "Forget a server's MCP
      OAuth login: its record removed from mcp-auth.json, and the managed Authorization header from mcp.json".
  - `servers`' doc: "an entry sending its own `Authorization` needs no login" → "an entry sending an `Authorization` of
    its own (not the managed `mcp-auth token` command) needs no login".

  In `crates/overlord/src/cli/omp.rs`, the module doc's second sentence "Its MCP logins are omp's own (its `agent.db`)."
  becomes "Its own MCP logins (`/mcp`, kept in its `agent.db`) are apart from Overlord's (`mcp-auth.json`, Settings ›
  MCP logins), which reach it through the `Authorization` header Overlord writes in `mcp.json`."

  In `web/src/features/settings/McpLogins.tsx`:
  - header comment l.6-7, "Agents use a new login at their next request; a session whose server failed to start lists
    its tools once it restarts." → "A new login reaches the sessions started after it (overlordd writes the
    `Authorization` header that has omp fetch the token into `mcp.json`); a running session keeps what it connected with
    until it restarts." (rewrap at 120 columns, ` * ` prefix);
  - the paragraph l.135-137 becomes:

```tsx
        The HTTP servers of the agents' mcp.json. A login is stored for every agent: sessions started
        from now on use it, and a running session keeps what it connected with until it restarts.
```

- [ ] **Step 4: Run the tests, regenerate the OpenAPI document, run the web gate**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(api_mcp_auth::)'`
Expected: PASS.
Run: `just openapi && git diff --stat openapi.json`
Expected: `openapi.json` changes in the three summaries only.
Run: `just web-gate`
Expected: PASS (biome, tsc, vitest; the client regenerated from `openapi.json` differs in comments only). If biome
reports the paragraph's wrapping, apply its fix (`cd web && bunx biome check --write src/features/settings/McpLogins.tsx`).

- [ ] **Step 5: Commit**

```bash
cargo fmt --all
git add crates/overlord/src/api/routes/mcp_auth.rs crates/overlord/tests/it/api_mcp_auth.rs crates/overlord/src/cli/omp.rs web/src/features/settings/McpLogins.tsx openapi.json
git commit -m "feat(mcp-auth): a login or logout gives mcp.json the header that has omp fetch the token"
```

### Task 5: the real omp fetches the bearer through `mcp-auth token` (`just test-omp`)

**Files:**
- Modify: `crates/overlord/tests/it/omp_real.rs` (module doc, imports, a fake HTTP MCP server, two helpers, two tests)

**Interfaces:**
- Consumes: Task 1 (the verb, as `CARGO_BIN_EXE_overlord`), Task 2 (`overlord::mcp_auth::token_header`), Task 3
  (`overlord::omp::ensure` writes the header); `contained`, `frame_where`, `omp_usable`, `STEP`, `FakeAnthropic`
  (Precondition 8); `overlord::mcp_auth::{AuthRecord, AuthStore, now_ms}`.
- Produces: two `#[ignore]` tests named `omp_real_*`, which `just test-omp` runs. New file-private names: `McpState`,
  `HttpMcp`, `answer_mcp`, `wrapped_overlord`, `prompt_once`, `login` (none is used by PR 2's additions).

- [ ] **Step 1: Write the tests.** In `crates/overlord/tests/it/omp_real.rs`:
  - module doc: append, before "Skipped (or failed …", the sentence "An HTTP MCP server with an MCP OAuth login gets its
    bearer from `overlord mcp-auth token`, which omp runs for the header overlord writes in `mcp.json` (the executable's
    path and a server's name holding a space), and again after a 401; a login whose token cannot be had sends no
    `Authorization` at all."
  - imports: merge into the existing `use` lines, adding only the names not yet imported:
    `std::sync::{Arc, Mutex}`; `axum::extract::State`; `axum::http::{HeaderMap, Method, StatusCode, Uri, header}`;
    `axum::response::{IntoResponse, Response}`; `overlord::mcp_auth::{AuthRecord, AuthStore, now_ms}`.
  - add after `contained`:

```rust
/// What the fake HTTP MCP server holds: the one bearer it accepts, its tools, each POST's path and `Authorization`, and
/// what its first refusal runs.
struct McpState {
    accept: String,
    tools: Vec<Value>,
    seen: Mutex<Vec<(String, Option<String>)>>,
    on_401: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

/// A loopback MCP server over Streamable HTTP, JSON answers only, at every path: `initialize`, `tools/list`, a
/// method-not-found error to any other request (omp's `server/discover` included, which sends it to `initialize`), 202
/// to a notification, 405 to anything but a POST. A POST without `Authorization: Bearer <accept>` is a 401.
struct HttpMcp {
    base: String,
    state: Arc<McpState>,
}

async fn answer_mcp(
    State(s): State<Arc<McpState>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    if method != Method::POST {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    s.seen
        .lock()
        .unwrap()
        .push((uri.path().to_owned(), bearer.clone()));
    if bearer.as_deref() != Some(format!("Bearer {}", s.accept).as_str()) {
        let then = s.on_401.lock().unwrap().take();
        if let Some(then) = then {
            then();
        }
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let message: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let Some(id) = message.get("id").cloned() else {
        return StatusCode::ACCEPTED.into_response();
    };
    let answer = match message["method"].as_str() {
        Some("initialize") => json!({"jsonrpc": "2.0", "id": id, "result": {
            "protocolVersion": message["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fake-http", "version": "1"},
        }}),
        Some("tools/list") => json!({"jsonrpc": "2.0", "id": id, "result": {"tools": s.tools}}),
        _ => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}}),
    };
    axum::Json(answer).into_response()
}

impl HttpMcp {
    async fn start(accept: &str, tools: Vec<Value>) -> HttpMcp {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(McpState {
            accept: accept.to_owned(),
            tools,
            seen: Mutex::default(),
            on_401: Mutex::default(),
        });
        let app = axum::Router::new()
            .fallback(answer_mcp)
            .with_state(Arc::clone(&state));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        HttpMcp { base, state }
    }

    fn on_first_401(&self, then: impl FnOnce() + Send + 'static) {
        *self.state.on_401.lock().unwrap() = Some(Box::new(then));
    }

    /// The `Authorization` of every POST to `path`, in order.
    fn authorizations(&self, path: &str) -> Vec<Option<String>> {
        self.state
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(at, _)| at == path)
            .map(|(_, bearer)| bearer.clone())
            .collect()
    }
}

/// This build's overlord behind a path holding a space (`<tmp>/bin dir/overlord`), as `OVERLORD_EXE` names it: the
/// managed header's quoting then meets the real omp's shell.
fn wrapped_overlord(tmp: &TempDir) -> String {
    let dir = tmp.path().join("bin dir");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("overlord");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nexec \"{}\" \"$@\"\n",
            env!("CARGO_BIN_EXE_overlord")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

/// omp in rpc-ui mode on `launch` with `env`, one prompt answered by the fake model `fake/m`, stdin closed: its stderr,
/// once it exited 0.
async fn prompt_once(tmp: &TempDir, env: &Env, launch: &overlord::omp::OmpLaunch) -> String {
    let mut cmd = Command::new(&launch.argv[0]);
    cmd.args(&launch.argv[1..])
        .args(["--mode", "rpc-ui", "--no-ui", "--model", "fake/m"])
        .env_clear()
        .envs(env.vars())
        .envs(&launch.env)
        .current_dir(tmp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for name in &launch.unset {
        cmd.env_remove(name);
    }
    let mut child = cmd.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut stderr = child.stderr.take().unwrap();
    let stderr_text = tokio::spawn(async move {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text).await;
        text
    });
    frame_where(&mut lines, "ready", |f| f["type"] == "ready").await;
    stdin
        .write_all(b"{\"type\":\"prompt\",\"id\":\"p\",\"message\":\"hi\"}\n")
        .await
        .unwrap();
    frame_where(&mut lines, "prompt_result", |f| {
        f["type"] == "prompt_result" && f["id"] == "p"
    })
    .await;
    drop(stdin);
    let status = tokio::time::timeout(STEP, async {
        while let Ok(Some(_)) = lines.next_line().await {}
        child.wait().await
    })
    .await
    .expect("omp did not exit after stdin closed")
    .unwrap();
    let stderr_text = stderr_text.await.unwrap();
    assert!(status.success(), "omp exited {status}: {stderr_text}");
    stderr_text
}

/// A login record for `url`: `access`, expiring `expires_in_ms` from now, with no refresh token.
fn login(access: &str, expires_in_ms: i64) -> AuthRecord {
    AuthRecord {
        access: access.to_owned(),
        expires: Some(now_ms() + expires_in_ms),
        ..AuthRecord::default()
    }
}
```

  - and the two tests at the end of the file:

```rust
#[ignore = "runs the real omp: just test-omp"]
#[tokio::test(flavor = "multi_thread")]
async fn omp_real_gets_a_logged_in_servers_bearer_from_mcp_auth_token_and_again_after_a_401() {
    if !omp_usable() {
        return;
    }
    let tmp = TempDir::new().unwrap();
    let (env, agent, _reopen) = contained(&tmp);
    let env = env.with("OVERLORD_STATE_DIR", tmp.path().join("state").to_string_lossy());
    let fake = FakeAnthropic::start().await;
    fake.write_models_yml(&agent, "fake", &["m"]);
    let ping = json!({"name": "ping", "description": "Answers pong.", "inputSchema": {"type": "object", "properties": {}}});
    let mcp = HttpMcp::start("new-token", vec![ping]).await;
    let url = format!("{}/mcp", mcp.base);
    let spaced_url = format!("{}/spaced", mcp.base);
    std::fs::write(
        agent.join("mcp.json"),
        json!({"mcpServers": {
            "fakehttp": {"type": "http", "url": url},
            "my docs": {"type": "http", "url": spaced_url},
        }})
        .to_string(),
    )
    .unwrap();
    let store = AuthStore::of(&agent);
    store
        .update(|r| {
            r.insert(url.clone(), login("old-token", 3_600_000));
            r.insert(spaced_url.clone(), login("new-token", 3_600_000));
        })
        .unwrap();
    // The server refuses the old token once, as it refuses a revoked one; meanwhile a new token is stored, as another
    // process's refresh would store it.
    let (rotated, rotated_url) = (store.clone(), url.clone());
    mcp.on_first_401(move || {
        rotated
            .update(|r| {
                if let Some(record) = r.get_mut(&rotated_url) {
                    record.access = "new-token".to_owned();
                }
            })
            .unwrap();
    });

    let launch = overlord::omp::ensure(&env, &wrapped_overlord(&tmp), false).unwrap();
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.join("mcp.json")).unwrap()).unwrap();
    assert_eq!(
        written["mcpServers"]["fakehttp"]["headers"]["Authorization"],
        json!(overlord::mcp_auth::token_header("fakehttp").unwrap())
    );
    let stderr = prompt_once(&tmp, &env, &launch).await;

    let seen = mcp.authorizations("/mcp");
    assert_eq!(
        seen.first().cloned().flatten().as_deref(),
        Some("Bearer old-token"),
        "{seen:?}\n{stderr}"
    );
    assert!(
        seen.len() > 1
            && seen[1..]
                .iter()
                .all(|b| b.as_deref() == Some("Bearer new-token")),
        "{seen:?}\n{stderr}"
    );
    let spaced = mcp.authorizations("/spaced");
    assert!(
        !spaced.is_empty()
            && spaced
                .iter()
                .all(|b| b.as_deref() == Some("Bearer new-token")),
        "the quoted name did not reach the command: {spaced:?}\n{stderr}"
    );
    assert!(
        fake.messages()
            .iter()
            .any(|m| m.body["system"].to_string().contains("mcp__fakehttp_ping")),
        "no system prompt lists mcp__fakehttp_ping\n{stderr}"
    );
}

#[ignore = "runs the real omp: just test-omp"]
#[tokio::test(flavor = "multi_thread")]
async fn omp_real_sends_no_authorization_when_mcp_auth_token_has_none_to_give() {
    if !omp_usable() {
        return;
    }
    let tmp = TempDir::new().unwrap();
    let (env, agent, _reopen) = contained(&tmp);
    let env = env.with("OVERLORD_STATE_DIR", tmp.path().join("state").to_string_lossy());
    let fake = FakeAnthropic::start().await;
    fake.write_models_yml(&agent, "fake", &["m"]);
    let mcp = HttpMcp::start("never-given", Vec::new()).await;
    let url = format!("{}/mcp", mcp.base);
    std::fs::write(
        agent.join("mcp.json"),
        json!({"mcpServers": {"fakehttp": {"type": "http", "url": url}}}).to_string(),
    )
    .unwrap();
    // A good login when omp is prepared, gone by the time omp connects (a logout between a session's launch and its
    // first request): the header is in `mcp.json`, and `mcp-auth token` exits 1 ("needs a login").
    let store = AuthStore::of(&agent);
    store
        .update(|r| r.insert(url.clone(), login("good", 3_600_000)))
        .unwrap();
    let launch = overlord::omp::ensure(&env, env!("CARGO_BIN_EXE_overlord"), false).unwrap();
    store.update(|r| r.remove(&url)).unwrap();
    let stderr = prompt_once(&tmp, &env, &launch).await;

    let seen = mcp.authorizations("/mcp");
    assert!(
        !seen.is_empty() && seen.iter().all(Option::is_none),
        "{seen:?}\n{stderr}"
    );
}
```

- [ ] **Step 2: Run them against the real omp**

Run: `just test-omp`
Expected: PASS: the existing `omp_real_*` tests, PR 2's, and the two new ones (`OVERLORD_REQUIRE_OMP=1` fails the run when
omp is missing or older than 19.4.0). If the first new test sees no `Authorization` at all, run the command omp runs by
hand to read its stderr: `OVERLORD_AGENT_DIR=<tmp>/agent OVERLORD_STATE_DIR=<tmp>/state "<tmp>/bin dir/overlord"
mcp-auth token fakehttp` (keep the temp dir with `TempDir::keep` while debugging).
Run: `cargo nextest run --locked -p overlord --test it -E 'test(omp_real)'`
Expected: the `omp_real_*` tests are skipped as ignored; the file compiles.

- [ ] **Step 3: Commit**

```bash
cargo fmt --all
git add crates/overlord/tests/it/omp_real.rs
git commit -m "test(omp): real omp fetches an MCP bearer through overlord mcp-auth token, again after a 401"
```

### Task 6: README, FEATURES, the `test-omp` recipe

**Files:**
- Modify: `README.md` ("Configure the agent": the `mcp.json` bullet and the last paragraph of `### omp`; "Develop and
  test": the `just test-omp` row)
- Modify: `docs/FEATURES.md` ("Agent runtime, models and MCP logins": the "MCP logins" bullet)
- Modify: `justfile` (the `[doc(...)]` of `test-omp`)

**Interfaces:**
- Consumes: Tasks 1-5 (the behaviour the text describes).
- Produces: docs only.

PR 2 rewrites the `mcp.json` bullet's first sentences, the `test-omp` row and the recipe's doc string; edit the text as
PR 2 left it, matching on the sentences quoted below, not on line numbers.

- [ ] **Step 1: README, `mcp.json`.** In the `mcp.json` bullet of "Configure the agent", after its sentence ending
  "and moves a `servers` list to `mcpServers`, the only key omp reads." append:

  ```markdown
  An `http` server that needs an OAuth login gets it from overlordd: Settings → MCP logins (or
  `overlord mcp-auth login <server>`) keeps its tokens in `mcp-auth.json`, and overlord gives the entry
  `"Authorization": "!\"${OVERLORD_EXE}\" mcp-auth token <server>"`. omp runs that command before it connects and again
  after a 401: it prints `Bearer <token>`, refreshed first when it expired, and fails without a login. The header is
  written at each omp start and right after a login or logout, so a session started afterwards uses the login and a
  running one keeps what it connected with until it restarts. A logout takes the header out; an `Authorization` you
  wrote yourself is never touched, and every server at a logged-in URL gets the header. Code: `src/mcp_auth/header.rs`.
  ```

- [ ] **Step 2: README, `### omp`.** In its last paragraph replace "apart from the `mcp-auth.json` of the logins overlord
  makes itself (Settings → MCP logins, `overlord mcp-auth`)." with "apart from the `mcp-auth.json` of the logins
  overlord makes itself (Settings → MCP logins, `overlord mcp-auth`), which reach omp through the header above. Where
  both hold a login for one server, overlord's header wins: an explicit `Authorization` turns omp's own login off for
  that server."

- [ ] **Step 3: README, `just test-omp`.** In the "Develop and test" table, the `just test-omp` row's description gains,
  before its closing ` |`: ", and a logged-in HTTP MCP server's bearer comes from `overlord mcp-auth token` (again after
  a 401)".

- [ ] **Step 4: FEATURES.** In `docs/FEATURES.md`, replace the "MCP logins" bullet with:

  ```markdown
  - **MCP logins.** Overlord logs in to OAuth MCP servers itself and keeps their tokens in `<agent dir>/mcp-auth.json` (`crates/overlord/src/mcp_auth/`). Settings › MCP logins lists the HTTP servers of `<agent dir>/mcp.json` (Overlord's own `overlord` entry excepted) with Login and Logout; the CLI twin is `overlord mcp-auth status|login <server>|logout <server>`. A logged-in server's `mcp.json` entry gets an `Authorization` header that has omp run `overlord mcp-auth token <server>`, which prints the server's bearer from `mcp-auth.json`, refreshed when it expired (`crates/overlord/src/mcp_auth/header.rs`, `crates/overlord/src/cli/mcp_auth.rs`); sessions started after a login use it. omp keeps its own MCP logins, made once per server in `overlord omp` → `/mcp` (`crates/overlord/src/cli/omp.rs`).
  ```

- [ ] **Step 5: `justfile`.** Append to the `test-omp` recipe's `[doc("…")]` text, inside its quotes:
  ", a logged-in MCP server's bearer comes from overlord mcp-auth token".

- [ ] **Step 6: Check the words**

Run: `rg -n "next request|mcp-auth token" README.md docs/FEATURES.md justfile web/src crates/overlord/src`
Expected: no "next request" about MCP logins anywhere; `mcp-auth token` in the README bullet, the FEATURES bullet, the
recipe, `cli/mcp_auth.rs`, `mcp_auth/header.rs`, `mcp_auth/mod.rs`, `omp.rs`, `cli/omp.rs`, `routes/mcp_auth.rs`.

- [ ] **Step 7: Commit**

```bash
git add README.md docs/FEATURES.md justfile
git commit -m "docs: MCP logins reach omp through overlord mcp-auth token"
```

### Task 7: the pull request's gates

**Files:** none new. A fix lands as its own commit (`fix(scope): …`) on the file it touches; amend nothing.

- [ ] **Step 1: Format and lint**

Run: `cargo fmt --all --check && just check`
Expected: clean (clippy `-D warnings` for `overlord-core`/`overlord-db` alone and the workspace; biome and tsc over
`scripts/` and `extension/`).

- [ ] **Step 2: The suites**

Run: `just test`
Expected: nextest PASS within `RS_TEST_BUDGET` (report the wall time if over it; do not raise the budget), the
extensions' `bun test` PASS, `packaging/macos/supervise.test.sh` PASS.
Run: `just web-gate`
Expected: PASS.
Run: `just test-omp`
Expected: PASS, the two tests of Task 5 included.

## Self-review

- Spec coverage: D5 and section 3 "MCP OAuth": the verb (Task 1), the managed header for each logged-in `http` server
  (Tasks 2, 3), written when the login completes and removed at logout (Task 4), never without a login (Task 2's tests),
  the user's `Authorization` and omp's fallback (Task 2, README). Testing item 3: a fake HTTP MCP server requiring a
  bearer, omp obtaining it through `!"${OVERLORD_EXE}" mcp-auth token` and again after a 401 (Task 5); "`overlord omp`
  sees an empty `overlord` server" is PR 2's test (Deviation 8). Docs: Task 6. Gates: Task 7.
- Placeholders: none; every code step carries its code; doc steps quote the text they replace.
- Names across tasks: `token_header(&str) -> Option<String>`, `is_token_header(&str) -> bool`,
  `follow_logins(&mut Map<String, Value>, &Records, i64)`, `AuthRecord::usable(&self, i64) -> bool` (Task 2) are used
  under those names in Tasks 3, 4, 5;
  `ensure_mcp_json(&Env) -> Result<(), Error>` (Task 3) in Task 4; `TOKEN_BOUND` (8 s) in Task 1 and Deviation 7.

## Open risks

1. **Revoked but unexpired tokens** (Deviation 6). If it bites, the command could treat a second run within a few
   seconds for one unchanged token as a refusal (omp runs it again only after a 401/403 or a reconnect) and pass it as
   `stale` to `refresh`; that needs a small per-URL record of the last token printed. Not done: no evidence yet.
2. **A path with `"`, `$`, `` ` `` or `\` in the overlord executable** breaks the double-quoted `${OVERLORD_EXE}` in the
   shell. Install paths are `~/.local/share/overlord/current/…` and Homebrew's; a HOME holding one of those characters
   is the only way in.
3. **Sessions can print MCP tokens.** `overlord mcp-auth token <server>` works from a session's bash, as
   `cat $OVERLORD_AGENT_DIR/mcp-auth.json` already does: the guard bars the state dir's secrets, not the agent dir's
   (Verified fact 5). Barring both is a guard change outside this spec.
4. **omp's header-command semantics are omp's.** Verified with omp 19.4.4 and pinned by Task 5's tests (expansion before
   the shell, quoting, re-run after a 401, no header when the command fails); a later omp that changed them fails
   `just test-omp`. That omp makes no OAuth discovery of its own behind a failed managed header was observed while
   planning (Verified fact 1) but is not pinned by a test.
5. **PR 2's plan predates #877.** It places the `overlord` filter in `routes/mcp_auth.rs::http_servers` with
   `load_mcp_config`, which #877 replaced by `mcp_auth/config.rs::http_servers`. Task 0 stops this plan if PR 2 landed
   without the filter.
6. **Rollback.** A binary older than this PR keeps the managed headers its predecessor wrote (it never removes an
   `Authorization`) but has no `mcp-auth token`, so those servers fail to connect, and omp's own `/mcp` login for them
   stays off while the header is there. After a downgrade, delete the entries' `Authorization` values that start with
   `!"${OVERLORD_EXE}" mcp-auth token` from the agent dir's `mcp.json`.

## Hardening decisions

Choices made while hardening this plan with no one to ask; each is the conservative one consistent with the spec.

1. **What "has a login" means.** Finding: writing the header for every record, an expired one with no refresh token
   included, would bind the server to a command that can only fail, and would switch off a working omp `/mcp` login of
   the same server (an explicit `Authorization` disables omp's fallback). Options: every record; records Settings shows
   as `logged-in`. Choice: the latter, through one `AuthRecord::usable` that `servers` now shares (Deviation 5).
2. **Concurrent rewrites of `mcp.json`.** Finding: a launch's rewrite that read the logins before a logout and wrote
   after the logout's own rewrite would bring the header back until the next launch. Options: leave it to the next
   launch; reuse `mcp-auth.json.lock` (held across network token requests by `refresh`, which would stall launches);
   a dedicated `mcp.json.lock`. Choice: the dedicated lock around read, pass and write (Task 3, Deviation 4).
3. **A server name holding `${`.** Finding: omp replaces it before the shell runs the command. Options: escape it
   (omp's expansion has no escape); skip the header. Choice: skip (Deviation 2).
4. **The real-omp proof of quoting.** Finding: the old design proved quoting only with `shlex::split` in a unit test.
   Choice: Task 5 runs the real omp with `OVERLORD_EXE` under a directory holding a space and a server named `my docs`.
5. **The failing-command case.** Finding: no test showed what omp sends when `mcp-auth token` fails. Choice: Task 5's
   second test (no `Authorization` at all), built on a login removed after the header was written, the path a logout
   racing a launch takes; with decision 1 an expired record no longer gets a header to fail.
6. **The `token` tests' stderr.** Finding: asserting an empty stderr on success would fail on any log line the CLI's
   start writes, which omp ignores. Choice: assert exit code and stdout on success; stderr's text on refusals.
7. **Stale Settings copy.** Finding: `McpLogins.tsx` tells the user running agents use a new login "at their next request",
   false once omp reads `mcp.json` only at its start. Choice: Task 4 rewrites it, with the callback page and README.
8. **Concurrent refreshes.** Finding: two servers at one URL make omp run two commands at once; without the store's lock
   a rotating refresh token would be spent twice. `refresh` already holds the lock; Task 1 adds a test that two
   commands refresh once.

