# overlordd owns the engine: architecture design

Status: approved in design review, 2026-12-04. Base: `main` at 57f3963, which holds #874 (sessions on a contained omp)
and #875. Delivered as a `gh stack` of five pull requests, the first branch stacked on #874's work.

## Goal

```
FRONT  <-- REST + SSE -->  overlordd  <-- HTTP (one API, one key) -->  Mimic  <-->  model providers
                               |
                               +-- supervises omp children (one per session)
                               +-- MCP: omp sessions <-> services; overlordd is itself one service (HTTP)
```

- **FRONT** (web SPA, CLI, Overlord.app) holds no model, no model config, no MCP. It talks to overlordd only, over REST
  and SSE, locally or remotely.
- **overlordd** runs locally or on a server. It owns the sessions (omp children), Overlord's tools (served over MCP
  HTTP), the model gateway client, settings and state.
- **omp** is the only harness. It stays contained in Overlord's directories exactly as #874 does it
  (`PI_CODING_AGENT_DIR` = Overlord's agent dir, `PI_CONFIG_DIR`/`PI_NATIVES_DIR` under `<overlord root>/omp`, the
  forced `--config` overlay, nothing under `~/.omp`). That containment is not changed by this work.
- **Mimic** is one HTTP API at one URL with one key: `http://localhost:<port>` on the same Mac, `https://<server>`
  remotely. Overlord assumes that API serves every route it needs, `/status` included (see
  [Assumption on Mimic](#assumption-on-mimic)).

## Decisions

| # | Decision | Rejected |
|---|---|---|
| D1 | omp is the only runtime; Overlord's native agent (`crates/overlord-agent` harness) is deleted | keeping the native agent as default or as per-role alternative |
| D2 | overlordd spawns and supervises the omp children itself; the session-host process goes | keeping the session host so an overlordd restart spares running turns |
| D3 | omp calls Mimic directly through a `models.yml` overlordd generates | proxying model traffic through overlordd |
| D4 | overlordd serves Overlord's tools as an HTTP MCP server; omp connects to it like any service | stdio bridge (`overlord mcp`); extension-registered tools (full schemas per request) |
| D5 | overlordd owns MCP OAuth; omp fetches tokens with a `!overlord mcp-auth token <server>` header command | logins only through omp's TUI; writing into omp's `agent.db` |
| D6 | Mimic's gateway is configured by `mimic.url` and a key, nothing else; `/status` and `/requests` are read on Mimic's control API (`control.json`), which the gateway does not serve | a `control.json` setting of its own |
| D7 | every model call (omp turns; overlordd's one-shots through `omp -p`; the catalog through `omp models --json`; the watcher; doctor) goes to Mimic; no direct Anthropic, no other provider | `models.yml` with arbitrary providers; a separate model client inside overlordd |
| D8 | the front keeps REST for commands, gets one SSE change stream replacing every poll; the per-chat event stream stays | one WebSocket; leaving polling in place |
| D9 | Overlord.app opens the URL in `~/.config/overlord/client.json`, the same file the CLI uses | a second front-target setting |

Accepted consequences:

- An overlordd restart (upgrade, crash) stops the omp children; at boot they relaunch on their session files and an
  unfinished turn continues.
- Without omp installed, sessions do not start: there is no fallback runtime. `doctor --host` fails.
- Mimic serves `/status` and `/requests` on its control API only: the usage bar and the 429 watch read them there,
  with the token in Mimic's `control.json`, which never leaves overlordd.

## Processes after the change

| Process | Started by | Role |
|---|---|---|
| overlordd (`overlord daemon`) | launchd → `packaging/macos/supervise.sh`, daemon half only | REST API + SSE, jobs, cron, supervisor of every omp child, Overlord's MCP server (`/api/mcp`), the Mimic client |
| omp, one per session | overlordd's supervisor | turns, tools, skills, compaction, MCP client (tools as commands), Overlord's extensions |
| MCP services | each omp session (stdio), or remote (HTTP) | external tools; `overlord` is one of them, served by overlordd |
| Mimic | its own app or server | the only model gateway |
| Front | the user | SPA served by overlordd; CLI over REST (`client.json`); Overlord.app opens a URL |

Removed processes: `overlord session-host`, `overlord agent --mode rpc-ui`, `overlord mcp`.

## 1. overlordd hosts the omp children

Today overlordd reaches the children through `session-host.sock` (protocol 5, `rpc/protocol.rs`, `rpc/server.rs`,
`rpc/client.rs`, `rpc/host_main.rs`), and only hosts them itself as a fallback (`rpc/hosting.rs`, with `store: None`).

After:

- The daemon-hosted path is the only path. The `Supervisor` (`rpc/supervisor/`) runs inside overlordd and always
  persists to the sessions store (today's `session-host.json`, `StoredEntry` v2 format, path from
  `SESSION_HOST_STORE`), on every change it persists today (home, rename, start, stop, session-file change,
  set-model, move, handshake end, entry drop).
- The `Backend` trait (`rpc/backend.rs`) stays; its implementations are the supervisor and an in-memory test fake.
  The socket client goes; the testkit's `FakeSessionHost` loses its socket and becomes that in-memory `Backend`, with
  which test daemons are built.
- Kept unchanged: the watch ring (`rpc/watch.rs`) and its cursor/hello/reset semantics consumed by `api/events.rs`;
  ask dialogs; restart backoff; the omp `rpc-ui` dialect to the children; the allowlisted agent commands
  (`rpc/agent_commands.rs`).
- Stop, two cases:
  - **Restart for an upgrade** (the path that asks the session host for a `restart` today): overlordd waits for every
    child's quiet point (`Supervisor::wait_quiet`, at most `QUIET_BOUND`, moved from `rpc/host_main.rs`), keeps the
    store, stops the children with SIGTERM and exits.
  - **Any other stop** (launchd's SIGTERM, `kickstart -k`, a crash): no wait. On SIGTERM overlordd keeps the store and
    stops the children with SIGTERM at once; a turn cut there resumes at boot (`exited_mid_turn`). Killed outright,
    overlordd leaves its children orphaned; the next boot reaps them.
- Boot: overlordd loads the store, reaps children orphaned by a previous process (`orphan_alive`), drops the asks the
  previous children had raised (`gone(None)`, as at a session host's boot today: a relaunched child does not hold its
  predecessor's forms), relaunches each startable entry with `--resume`, and continues an interrupted turn
  (`continue_cut_turn`, else `CUT_TURN_PROMPT`).
- First boot after the upgrade: the store written by the old session host is adopted as is; its children, orphaned
  when the old session host stopped, are reaped by pid before relaunch.
- Removed: `overlord session-host` (with `--ping`, `--protocol`), the socket protocol, server and client, the
  daemon's "host if no session host answers" path, the legacy store conversion (`convert_old_store`, `OldEntry`,
  `AGENT_HOST_V2_STORE`), and in `supervise.sh` the session-host half (`supervise_session_host`, `give_up`,
  `alert_main`, `session_host_up`, `HOST_TAKEN`, `given_up`, `watch_both`, the session-host lines of
  `reap_last_job`). The `session-host.given-up` marker file goes with it.
- CLI verbs that opened the socket in the CLI process (`cron run`, `supervisor tickets`) go through REST (`POST
  /api/verb`) like every other verb.
- `foreground` (pid and argv, used by `swarm/set_model.rs` and `swarm/reassign.rs`) keeps working: the supervisor
  still knows each child's pid and argv.

## 2. Overlord's tools over MCP HTTP

`/api/mcp` already serves a session's verbs as a stateless Streamable HTTP MCP server (JSON answers, revisions
2024-11-05 to 2025-06-18; `api/routes/mcp.rs`). The managed `overlord` entry `omp.rs` writes into the agent dir's
`mcp.json` becomes:

```json
"overlord": {
  "type": "http",
  "url": "${OVERLORD_URL}/api/mcp",
  "headers": { "Authorization": "Bearer ${OVERLORD_TOKEN}" }
}
```

- omp expands `${VAR}` in `url` and `headers` at discovery (omp docs, `mcp-config.md`, "Discovery-time `${...}`
  expansion"); `OVERLORD_URL` and `OVERLORD_TOKEN` are already in each session's env (`bind::session_env`).
- An omp outside any session, `overlord omp` (the user's TUI), gets `OVERLORD_URL` (the daemon's URL) and
  `OVERLORD_TOKEN` (the API token in `$OVERLORD_STATE_DIR/api-token`) from `overlord omp` itself. `/api/mcp` lists no
  tool to a caller that is not a session, so that omp sees an empty `overlord` server: no 401, no tool, the same as the
  bridge's tokenless empty server today.
- Unchanged: the per-role catalogue (`cli/tools.rs`), dispatch through `verbs.run_for` as the session, the `mcp.call`
  audit row, the guard's `overlord-tool` rule, and omp presenting MCP tools as bash commands (`tools.commands`).
- Removed: `mcp_bridge.rs`, the `overlord mcp` verb.

Hooks are the omp extensions in `extension/` (ask, ticket_card, merge guard, processes, wake), unchanged from #874.
They call `POST /api/verb` and spawn `overlord guard …` locally; omp always runs on overlordd's host, so that holds
for a remote overlordd too.

## 3. omp only: delivered by `refactor/remove-native-agent`

The removal of the native agent is delivered by another branch, `refactor/remove-native-agent` (agent 54652), which
merges before this stack and which the stack rebases onto. It removes `crates/overlord-agent` and
`crates/overlord-session`, `agent_cmd.rs`, `agent_hooks/`, the `runtime.*` rows and `runtime.rs`, the native fallback
(protocol 6), and makes omp a required `doctor --host` row. It moves overlordd's one-shots to `omp -p` (contained),
the catalog to `omp models --json`, the `models.yml` writer into `overlord::models_file`, and MCP OAuth (store, OAuth
code, `routes/mcp_auth.rs`, Settings → MCP logins, the `mcp-auth` verb) into the overlord crate.

This stack's PR 3 keeps only what that branch does not do: the MCP OAuth tokens handed to omp, below.

### MCP OAuth

overlordd stays the owner of MCP OAuth (Settings → MCP logins, `routes/mcp_auth.rs`, tokens in
`<agent dir>/mcp-auth.json`).

- `overlord mcp-auth` (today `status`, `login`, `logout`, all through REST) gains `token <server>`, which unlike its
  siblings runs locally: it reads `mcp-auth.json`, refreshes the token first when it expired, prints
  `Bearer <access token>` (the whole header value, since omp uses the command's trimmed stdout as is), and exits
  non-zero when the server has no login.
- For each `http` server of `mcp.json` that has a login, the managed `mcp.json` carries
  `"headers": {"Authorization": "!${OVERLORD_EXE} mcp-auth token <server>"}`: `${OVERLORD_EXE}` is the absolute
  path of the overlord executable that #874 already sets in omp's env and uses for its managed entry, expanded at
  discovery, so the command does not depend on PATH. omp runs a `!command` header before
  connecting and again when the server answers 401/403 (omp docs, `mcp-config.md`, "Pre-connect env/header
  resolution"); an explicit `Authorization` header disables omp's own URL-keyed OAuth fallback for that server.
- The header is written when the login completes and removed at logout; it is never written for servers without a
  login.
- The OAuth code lives in the overlord crate after `refactor/remove-native-agent`.

## 4. The Mimic gateway

### Configuration

| Item | Where |
|---|---|
| `mimic.url` | `overlordd.json` (`DAEMON_SETTINGS`), e.g. `http://localhost:8787` or `https://mimic.example.com` |
| the key | `<state>/mimic-key`, mode 0600 |

There is no other Mimic setting. Removed: reading `config.json`, `local-key`, and `OVERLORD_MIMIC_CONTROL`. Mimic's
`control.json` (`~/Library/Application Support/SherpasProxy/control.json`) is read for its control API only.

Every Mimic gateway route is under `mimic.url` with `Authorization: Bearer <key>`: `/v1/messages`, `/v1/models`.
`/status` and `/requests` are on the control API, `http://127.0.0.1:<port>` with `Authorization: Bearer <token>`.

### `models.yml` is overlordd's

overlordd writes `<agent dir>/models.yml` at boot, when `mimic.url` or the key changes, and after each catalog
refresh:

```yaml
# Generated by overlordd from mimic.url; edits are overwritten.
providers:
  mimic:
    baseUrl: <mimic.url>
    api: anthropic-messages
    apiKey: "!cat '<state>/mimic-key'"
    models:
      - { id: <id>, contextWindow: <n>, maxTokens: <n> }   # from GET /v1/models
```

- `models` comes from overlordd's own `GET {mimic.url}/v1/models`, with each model's window and output limit as #866
  takes them. When the catalog cannot be fetched, the last file written stays.
- `mimic/auto`, `mimic/auto-eco`, `mimic/auto-max` are ordinary ids; if `/v1/models` does not list them they are
  added as fixed entries (to be checked against Mimic during planning).
- omp's model picker (`get_model_picker`) therefore lists exactly Mimic's models.

### Model refs

- Format stays `mimic/<id>[:level]`.
- A one-off migration rewrites every stored ref of another provider (`anthropic/<id>` → `mimic/<id>`, keeping the
  level) in the settings rows (`workspace.model`, `model.<role>…`, `reviewers.model`, `footprint.model`,
  `watchers.model`, `navigator.model`), `sessions.model` and `workspaces.model`.
- `watchers.model`'s default becomes `mimic/claude-sonnet-5-5:low`.

### One path to Mimic

Every model call reaches Mimic through the generated `models.yml`: omp's turns, overlordd's one-shots (`omp -p`:
titles, scout scan, reply and follow-up drafts, footprint) and the catalog (`omp models --json`, used by
`swarm/models.rs`, `/api/models`, set-model validation, watch429). The ticket watcher's own Messages call and
`doctor --host`'s check call `{mimic.url}` with the key. The usage status reads `GET /status` on Mimic's control API
(usage bar, watch429).

### Removed

- "Delegate everything to Mimic" (`mimic_mode.rs`, `models.mimic`, `models.mimic-tier`, `models.mimic-moved`, the
  tiers-only picker): Mimic is the only gateway; the tiers are models.
- Direct Anthropic: the `anthropic_api_key` secret, `model::with_anthropic_key`, the watcher's `anthropic/` branch, the
  implicit `anthropic` provider.
- Setup's `POST /api/setup/models/anthropic` and `/provider`, their web parts, and the Keychain key store
  (`HostKeyStore`). Setup has one Mimic card: URL (prefilled `http://localhost:8787`) and key.

### Upgrade

- When `mimic.url` is unset and the existing `models.yml` has a `mimic` provider, overlordd sets `mimic.url` from its
  `baseUrl` and writes its key (resolving a `!command` value) to `<state>/mimic-key`, once. Otherwise setup asks.
- The previous file is kept once as `models.yml.pre-mimic`.

### Failures

- Mimic unreachable: omp still starts; each turn's provider error shows in the chat as today. `preflight` and
  `doctor --host` report `Mimic unreachable at <url>`. One-shots fail with that message; callers that degrade today
  (titles, scout) still degrade.
- `/status` not served or failing: no usage status, as today.

## 5. The front

### One change stream

`GET /api/stream` (SSE), one per front, sends `changed` events naming a topic, plus the existing 15 s heartbeat.

| Topic | Replaces the poll in |
|---|---|
| `snapshot` | `lib/snapshot.ts` |
| `sessions` | `shell/Shell.tsx` |
| `todos` | `shell/Shell.tsx` |
| `status:<session>` | `chat/query.ts` |
| `titles:<session>` | `chat/navigator/useTitles.ts` |
| `merge` | `merge/query.ts` |
| `processes` | `processes/query.ts` |
| `usage` | `usage/query.ts` |
| `upgrade` | `upgrade/query.ts` |
| `preflight` | `setup/query.ts` |
| `mcp-auth` | `settings/McpLogins.tsx` |
| `mimic` | `settings/MimicCard.tsx` |

- Server: while at least one stream is open, a 1 s tick computes a fingerprint per topic from the reads the polls make
  today and emits the topics whose fingerprint changed. With no stream open, the tick does not run. Per-session topics
  cover every session (status is read from the in-process supervisor, so this is cheap); the front ignores a topic it
  holds no query for. The subscription never changes, so the stream reconnects only after a drop.
- Web: one `EventSource` in the shell; `changed` invalidates that topic's React Query keys; a reconnect, which only
  follows a drop, invalidates all.
  Every `refetchInterval` above goes.
- The chat stream `GET /api/sessions/{id}/events` stays as it is (transcript join, cursors, replay).
- Auth as the other routes: the web app's passkey session cookie (`EventSource` with `withCredentials`, as the chat
  stream does), or a bearer token for other clients; CORS through `OVERLORD_WEB_ORIGINS`.

### Overlord.app

`packaging/macos/app/launcher.sh` reads `url` from `~/.config/overlord/client.json` (written by `overlord client
enroll --url`, read by the CLI).

- No file, or a loopback URL: today's behaviour (install the LaunchAgents when missing, wait on `/healthz`, open the
  URL, through `/enroll#token=…` on a fresh install), with the URL opened as is instead of the hard-coded
  `localhost`.
- Any other URL: open it; no `launchctl`, no local health wait, no enroll token.

## Delivery

`gh stack` on `main` once `refactor/remove-native-agent` has merged (until then, on that branch); each pull request
leaves the product working. Pull request 5 is independent of 1–4 and sits on top only because a stack is linear. The
native agent is already gone below the stack.

| # | Branch | Content | Sections |
|---|---|---|---|
| 1 | `feat/daemon-hosts-omp` | overlordd hosts the children; session host removed | 1 |
| 2 | `feat/overlord-mcp-http` | `overlord` MCP over HTTP; bridge removed | 2 |
| 3 | `feat/mcp-auth-omp` | MCP OAuth tokens handed to omp through `!overlord mcp-auth token` | 3 |
| 4 | `feat/mimic-gateway` | Mimic as the only gateway | 4 |
| 5 | `feat/front-change-stream` | `/api/stream`; launcher URL | 5 |

## Testing

Every pull request passes `just check`, `just test` (nextest, within `RS_TEST_BUDGET`), `just web-gate`, `just
test-omp` (real omp) and `packaging/macos/supervise.test.sh`. Added per pull request:

1. The supervisor tests run against overlordd's in-process supervisor on `fake-agent` (`OVERLORD_OMP` pointing at
   it). overlordd killed mid-turn
   and restarted: the session resumes on its file and the turn continues. An upgrade restart waits for the quiet
   point; a SIGTERM does not. Adoption of an old store with an orphaned child: the orphan is reaped, its asks
   dropped, the session relaunched.
2. `test-omp`: real omp lists Overlord's tools as commands through the `http` entry, one call runs the verb, and the
   `mcp.call` audit row is written.
3. A fake HTTP MCP server that requires a bearer: omp obtains it through `!${OVERLORD_EXE} mcp-auth token`, and again
   after a 401. `overlord omp` sees an empty `overlord` server.
4. `fake_anthropic` as a fake Mimic: `models.yml` generated from `/v1/models`, the last file kept when the catalog
   fails, ref migration, the upgrade from an existing `mimic` provider, `/status`, and an unreachable Mimic reported by
   preflight and doctor.
5. Server: a topic is emitted only when its fingerprint changes; no tick without a stream. Web: `changed` invalidates
   the matching queries; reconnect invalidates all. Launcher: local and remote branches, in a shell test like
   `supervise.test.sh`.

## Docs

Each pull request updates the README sections whose behaviour it changes: How the pieces talk (session host, MCP
tools, hooks), Configure the agent, Runtimes (removed), the usage bar, setup, the web app. The changelog comes from
the conventional commits through release-please.

## Assumption on Mimic

Mimic serves `/status` and `/requests` only on proxyd's loopback control API (port and token from `control.json`), apart
from the gateway's `/v1/*`, which answers them 404. This design first assumed Mimic would serve every route at one URL
with one key; it does not, so overlordd reads both routes on the control API, and treats a missing `control.json` or a
404 as "no status".
