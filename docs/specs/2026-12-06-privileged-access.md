# Privileged access: vault tools for agents

Status: design approved by the owner on 2026-12-06. This spec settles what the design left open. The base is `main` at 7a126527 (6.3.0).

## Goal

Agents get the user's 1Password (`op`) and Bitwarden (`bw`) credentials through three Overlord tools and no other way:

- `request_privileged_access` opens a time-boxed window behind one Touch ID approval.
- `search_credential` returns references, never values.
- `with_credentials` runs one command with values filled in memory.

An optional command checker can review each `with_credentials` call before it runs.

**Threat model: mistakes, not malice.** The goal is to stop a secret from landing where it gets stored or forwarded: a session file, a log, a commit, the web chat, the model provider's or Mimic's records. Nothing here defends against an agent that sets out to steal a credential. Such defences are out of scope and are not built.

## Decisions

| # | Decision | Rejected |
|---|---|---|
| D1 | Vault sessions live in overlordd's memory only. overlordd runs `op signin` and `bw unlock` itself and never writes a session token to disk. | session files under `/tmp` or `~/.cache`; a token in any agent's env |
| D2 | One approval opens a window of 1 to 8 hours for every agent, host-wide. The user can close it from the panel, and it closes by itself when it ends. | one approval per call; per-session windows |
| D3 | The master passwords sit in a login-keychain item that only the vault helper reads, and only after a LocalAuthentication approval. Touch ID-gated Keychain items are out: the risk test below shows they fail under Overlord's ad-hoc signing. | data-protection keychain with `biometryCurrentSet`; a web form; a password in overlordd's settings |
| D4 | Master passwords and the Bitwarden two-step code are typed only into native macOS prompts that the helper draws. No HTTP route, OpenAPI schema, log line or audit row carries them. | the web app; the CLI's terminal prompt |
| D5 | overlordd keeps its own Bitwarden CLI data dir (`BITWARDENCLI_APPDATA_DIR=<state>/vault/bw`) and logs in there once by itself. It never reads or copies the user's `data.json`. | sharing the user's Bitwarden CLI data: each `bw unlock` would cut off the other side's session |
| D6 | The tools are verbs of the verb tree, reached through `/api/mcp` like every other Overlord tool. Their in-memory state is one `Vault` object in the overlordd process. | a separate MCP server; extension-registered tools |
| D7 | `with_credentials` puts values only into the child it runs: environment variables, stdin, or temporary files (mode 0600, deleted at exit). Never into argv or the command text. Its output is cleaned before it is returned. | a filled script returned to the agent; values in argv |
| D8 | Cleaning (`[secret]`) runs at three places: overlordd for `with_credentials` output, an omp `tool_result` hook for every tool result of every session, and overlordd's intake of child events and stderr. It is active from the first value handed out until overlordd restarts. | omp's own `secrets.enabled` (provider-visible text only; session files keep the raw value); cleaning at render time |
| D9 | The secret scan runs on `git commit` and `git push` inside the guard's `tool_call` check. It works on the hashes of the values handed out, plus gitleaks-style patterns, while cleaning is active. | git hooks installed in worktrees; running the `gitleaks` binary |
| D10 | Bad habits (`op read`, `op item get --reveal`, `bw get`, the old session files…) are caught by a new guard rule, `vault-habit`. The guard refuses each hit before it runs. | silent blocking |
| D11 | The tools are available to the Main and Builder roles. Reviewers and the orchestrator never get them. | every role |
| D12 | The command checker is a role, not a session: one stateless model call to Mimic per check, with its own prompt. It is off by default. | a pool session; checking by heuristics only |

## Risk test: a Touch ID-gated Keychain item

The design asked for this to be settled first. Probe run on the user's Mac on 2026-12-06: a Swift binary signed ad hoc (`codesign --sign -`, which is how Overlord signs everything; `packaging/macos/build-app.sh`, `release-build.yml`; there is no Developer ID and no entitlements file) called:

- `SecItemAdd` with `kSecUseDataProtectionKeychain` and `SecAccessControl(.biometryCurrentSet)` → **`-34018` "A required entitlement is not present"**. Nothing was created.
- `LAContext.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics)` and `(.deviceOwnerAuthentication)` → **true** (no prompt is shown by this call).

**So it is the fallback.** A Touch ID-gated item needs a provisioning-profile-backed signature with `keychain-access-groups`, which Overlord does not have. Instead:

- The master passwords sit in ordinary **login-keychain** generic-password items: service `io.spare-cycles.overlord.vault`, account `1password` or `bitwarden`. The vault helper creates them, so macOS trusts only the helper in the item's ACL.
- The helper reads an item only right after a **LocalAuthentication approval**: Touch ID, or the Mac password on a Mac without biometrics. That approval is the one the window request already asks for, so the user sees one prompt per window.
- The helper is signed ad hoc, so each upgrade changes its code identity. On the first read after an upgrade, macOS asks once for **the Mac password** to let the new helper read the item ("Always Allow"). This goes in the release notes of the pull request that ships the helper.

The one thing the probe could not check without prompting the user is that `evaluatePolicy` shows its dialog from overlordd. overlordd runs as a LaunchAgent in `gui/<uid>` (`packaging/macos/install`, `ProcessType Interactive`), and LocalAuthentication needs no entitlement. The user's first approval checks it by hand (see [Testing](#testing)). If the dialog does not show from the LaunchAgent, the helper is launched through `launchctl asuser` with the same protocol.

## 1. The vault in overlordd

New module `crates/overlord/src/vault/`. Every state below lives in the overlordd process and is lost when overlordd restarts. A restart closes the window (D1).

### `Vault`

- `Vault` is shared as `Arc<Vault>`. It is built once by the daemon, held in `ApiDeps`, and handed to every verb through `Invocation`, next to `rpc`: `ChildVerbs::run_for` sets `invocation.vault`.
- A vault verb run outside overlordd (plain CLI, no `vault`) refuses: `privileged access runs inside overlordd`.
- State:

  | Field | Content |
  |---|---|
  | `window` | `Closed`, or `Open { until, opened_ts, by_session, reason, providers }` |
  | `providers` | per provider: `Unlocked { token }` (the 1Password session token or `BW_SESSION`, in memory), or `Failed { why }`, or `Skipped { why }` (CLI missing, not configured) |
  | `handed` | the values handed out since overlordd started: each value, plus the SHA-256 of each of its forms (see [Cleaning](#4-output-cleaning)). This field outlives the window. |
- One `tokio::sync::Mutex` serializes requests, opens and closes. Searches and runs read under a short lock and never hold it while a child runs.

### Opening a window

`request_privileged_access(duration, reason)`:

1. `duration` must be `1h` to `8h` in whole hours, or minutes from 60 to 480. `reason` takes 1 to 200 characters. Anything else is refused.
2. A window already open returns its state, with no prompt. The `until` stays as it is: a longer window needs the user to revoke the current one and approve a new one.
3. Otherwise the helper asks for approval (`authenticate`) with the text `<session> asks for privileged access for <duration>: <reason>`. The call blocks until the user answers or 120 s pass. Denied, cancelled or timed out: refused, `the user did not approve privileged access`, plus an audit row.
4. For each provider whose CLI is on overlordd's `PATH` and which is configured:
   - The master password comes from `read-master <provider>`. The first time, or after a failed unlock, it comes from the native prompt (`ask-secret`) instead, and `store-master` saves it.
   - Unlock (below). A failed unlock with a stored password re-asks once through the native prompt, replaces the item, and retries once.
   - A provider that still fails is `Failed`. The window opens with whatever providers did unlock.
   - The password string is dropped as soon as the unlock returns.
5. A timer closes the window at `until`.
6. The answer (JSON) gives `until`, the state of each provider, and how to use the other two tools:

   ```
   search_credential(query) finds an item and gives refs such as op://Vault/Item/field or bw://<id>/<field>; with_credentials(intent, command, env|stdin|file…) runs a command with those refs filled.
   ```

Providers:

| | 1Password | Bitwarden |
|---|---|---|
| account | `OVERLORD_VAULT_OP_ACCOUNT` (host setting, `overlordd.json`); empty means the only account in `op account list --format json`, and several accounts with no setting is refused, naming them | `OVERLORD_VAULT_BW_EMAIL` (host setting) |
| unlock | `op signin --account <a> --raw`, password on stdin; the token is the trimmed stdout | first time: `bw login <email> --passwordenv OVERLORD_BW_PASSWORD --raw`; if bw asks for a two-step code, the helper's `ask-secret` code prompt, then the same login with `--method <OVERLORD_VAULT_BW_TWO_STEP, default 0> --code <code>`; then `bw unlock --passwordenv OVERLORD_BW_PASSWORD --raw` and `bw sync` |
| token handed to `op`/`bw` | env `OP_SESSION_<account user id>` | env `BW_SESSION` |
| own state | `op`'s own config (shared with the user's shell; several signed-in sessions live side by side) | `BITWARDENCLI_APPDATA_DIR=<state>/vault/bw`, mode 0700 (D5) |
| keepalive | `op whoami` every 10 min while open (1Password drops a session after 30 min idle) | none |
| close | `op signout --account <a>` with the session env | `bw lock` in overlordd's dir |

- overlordd runs every `op`/`bw` call through `Exec`, with the token or password only in the child's env and the password only on stdin or in `--passwordenv`, never in argv. Each call's stdout is parsed in memory and never logged. Its stderr is cleaned before it can reach an error text.
- The user's shell `ops`/`bws`, `/tmp/.op-session`, `/tmp/.bw-session`, `~/.cache/op-session`, `~/.cache/bw-session` and their Bitwarden CLI data are never read, written or removed.

### Closing a window

At `until`, when the user revokes from the panel (`POST /api/privileged/revoke`, the user's principal only), or on overlordd's SIGTERM:

1. Kill every running `with_credentials` child (see [with_credentials](#3-with_credentials)).
2. Run each provider's close command, then drop the tokens.
3. Write an audit row.

`handed` stays: cleaning and the scan go on catching what was handed out.

### The platform seam

```rust
trait VaultPlatform: Send + Sync {
    fn authenticate(&self, reason: &str, timeout: Duration) -> Result<Approved, Denied>;
    fn read_master(&self, provider: Provider) -> Result<Option<Secret>, Error>;
    fn store_master(&self, provider: Provider, secret: &Secret) -> Result<(), Error>;
    fn ask_secret(&self, prompt: SecretPrompt) -> Result<Option<Secret>, Error>; // master password or two-step code
}
```

- `MacPlatform` runs the helper. `Unsupported` (Linux, Windows) refuses `request_privileged_access` with `privileged access needs macOS for now`. Tests use `FakePlatform`.
- When `$OVERLORD_UNDER_TEST` is set, `MacPlatform` is never built, as `upgrade/release.rs` already does: no test ever reaches the Keychain or a prompt.
- `Secret` wraps a `String`. Its `Debug`/`Display` print `[secret]`, and it is never `Serialize`.

### The helper: `overlord-vault-helper`

- Source in Swift, `packaging/macos/vault-helper/main.swift`, because Rust's `unsafe` ban (`DESIGN.md`, "No `unsafe`") rules out calling LocalAuthentication from Rust.
- Built by `packaging/release/build.sh` with `swiftc -O`, signed ad hoc, and installed as `<tree>/bin/overlord-vault-helper` next to `bin/overlord`. overlordd finds it next to its own executable.
- Protocol, one subcommand per run:

  | Subcommand | Does | Output |
  |---|---|---|
  | `authenticate --reason <text> --timeout <s>` | `LAContext.evaluatePolicy(.deviceOwnerAuthentication)` | exit 0 approved, 1 denied, 2 timed out |
  | `read-master --account <1password\|bitwarden>` | reads the item | the secret on stdout; exit 3 when there is none |
  | `store-master --account <…>` | creates or replaces the item from stdin | nothing |
  | `ask-secret --title <text> --kind <password\|code>` | an `NSAlert` with an `NSSecureTextField` | the text on stdout; exit 1 when cancelled |

- Secrets travel only on its stdin and stdout pipes. Its argv holds titles and reasons only.

## 2. `search_credential`

`search_credential(query, provider?)`, with `provider` one of `1password` or `bitwarden`, default both:

- Refused while no window is open: `no privileged access window is open: call request_privileged_access first`. The same refusal applies to `with_credentials`.
- 1Password: `op item list --format json`, matched on the title, then `op item get <id> --format json` for each candidate to learn its field labels and types.
- Bitwarden: `bw list items --search <query>`.
- The JSON is parsed in overlordd. Every value is dropped before anything is built.
- Matching: an exact title match, case-insensitive, returns only that item. Otherwise up to 10 items, sorted by how well they match.
- Answer, refs only:

  ```json
  {"items": [{"provider": "1password", "vault": "Private", "item": "GitHub", "id": "abc…",
               "fields": [{"label": "token", "type": "concealed", "ref": "op://Private/GitHub/token"}]}]}
  ```

- Refs:
  - 1Password: secret references (`op://<vault>/<item>/<field>`). The vault or item id replaces a name that holds `/` or is shared by several items.
  - Bitwarden: `bw://<item id>/<field>`, with field one of `username`, `password`, `totp`, `notes`, `uri`, or a custom field's name.
- An audit row records the query and the refs returned.

## 3. `with_credentials`

Arguments (verb options; the tool's schema is generated from them as for every tool):

| Argument | Required | Meaning |
|---|---|---|
| `intent` | yes | 1 to 140 characters: what the command is for. Refused above 140 (`intent is <n> characters; keep it under 140`), checker on or off |
| `command` | yes | the command line, run by `/bin/bash -c` |
| `env` | no, repeated | `NAME=<template>`; the filled template becomes the variable |
| `file` | no, repeated | `NAME=<template>`; the filled template goes into a temporary file whose path becomes `$NAME` |
| `stdin` | no | a template fed to the command's stdin |
| `cwd` | no | default: the calling session's home directory (its worktree) |
| `timeout` | no | seconds; default 300, at most 540, under omp's 10-minute MCP tool-call deadline |

- A **template** is text in which `{{op://…}}` or `{{bw://…}}` marks a value. A whole-value `env` entry may name a ref bare: `GH_TOKEN=op://Private/GitHub/token`.
- `command` must hold no ref and no handed-out value. If it does, the call is refused (`refs go in env, file or stdin, never in the command`).
- Steps:
  1. Validate everything above, and check that every ref resolves within the window's unlocked providers.
  2. Run the command checker when it is on ([section 9](#9-command-checker)).
  3. Resolve each ref: `op read` for 1Password, or the field out of `bw get item <id>`, with the session env. Values go into `handed` before the child starts.
  4. Spawn `/bin/bash -c <command>` in its own process group (`Command::process_group(0)`). Its env is the session's agent env (OP_*/BW_* stripped, [section 7](#7-agent-environment)) plus the filled `env` entries and the `file` paths. Temporary files are written under a fresh 0700 dir in `$TMPDIR`.
  5. Collect stdout and stderr, up to 1 MiB each with the rest dropped and marked.
  6. When the child exits, times out or the window closes: SIGTERM the process group, wait 2 s, SIGKILL it. Then kill any process still descended from the child (walked with `sysinfo` by parent pid), and delete the temporary dir.
- Answer: `{"exit": n, "stdout": "…", "stderr": "…", "timed_out": bool, "killed": n}`, cleaned ([section 4](#4-output-cleaning)) before it leaves the verb. The filled templates are never returned.
- An audit row gives the intent, the command, the refs and the exit code.
- **Accepted limit:** a process that detaches from its parent (double fork to launchd) escapes step 6. Under the mistake threat model, that is a documented limit, not a defended path.

## 4. Output cleaning

`overlord_core::clean::Cleaner`. One instance lives in the `Vault`, fed from `handed`.

- **Forms of a value v**, matched in that order:
  - v itself
  - standard and URL-safe base64 of v, padded and unpadded
  - percent-encoding of v
  - the JSON-escaped body of v
  - for a value with line breaks (PEM and the like): the whole value, the `\n`-escaped value, and each line of at least 16 characters on its own
- **Minimum length:** a value shorter than 8 characters is not matched in free text, so a short PIN does not blank every `1234`. It still counts for the refusal that keeps values out of `command`.
- **Patterns:** the credential shapes of `overlord_core::redact` (GitHub, Slack, `sk-`, AWS, `ovl_` tokens) are lifted into a list `clean` and `redact` share, plus PEM private-key blocks and JWTs.
- **Replacement:** every match becomes `[secret]`.
- **Active:** from the first value handed out until overlordd restarts. Before that, cleaning is a no-op, so no session's output changes on a host that never opened a window.

Where it runs, so that nothing is stored before it:

| Sink | Where the cleaning runs |
|---|---|
| `with_credentials` answer | in the verb, before `Output` |
| every tool result of every session (bash, read, MCP, subagents): session file, provider request, Mimic's log, `message_end` consumers | a new omp extension, `extension/overlord-clean.ts`, on `tool_result`. It posts the result's text blocks to `POST /api/privileged/clean` (session bearer) and patches `content` with the answer. omp's `tool_result` may patch content before persistence (omp docs, `extensions.md`, "Tool lifecycle"); the local stub `extension/types/pi-coding-agent.d.ts` gains the event. |
| omp spill files (`local://<id>.log`, written while a command runs, before `tool_result`) | the same hook. When the result names an artifact (`details` truncation or `minimized` `artifactId`), it posts the artifact's path, and overlordd cleans the file in place. Only paths under the calling session's own artifact dir are accepted. |
| streamed tool output (`tool_execution_update`) and every child event → watch ring, SSE chat stream, DB rows derived from them | overlordd's RPC intake of child events (`rpc/supervisor/`), before the watch ring |
| child stderr → `core.log` | the `exited()` stderr ring in `child.rs`, before `self.log` |
| audit rows, refusal texts | through the cleaner (they carry no value by construction; the cleaning is a second net) |

- When `/api/privileged/clean` cannot be reached, the hook leaves the result as it is and prints a warning in the session, the same fail-open choice `overlord-merge-guard.ts` makes when its checker fails. Under the mistake model, a dead overlordd also means no window and no new values.

## 5. Secret scan before a commit or push

- The guard (`overlord guard check`, run by `overlord-merge-guard.ts` on every `tool_call`) already reads `git` commands. For `git commit` and `git push` in a session, while cleaning is active, it calls `POST /api/privileged/scan` with `{cwd, kind}`.
- overlordd reads the change itself in that `cwd`:
  - commit: `git diff --cached`
  - push: `git log -p @{upstream}..HEAD`, else `origin/<default branch>..HEAD`
- It scans the added lines:
  - every token (split on whitespace, quotes and `=:,;`), and its base64 decoding when it decodes to text, is hashed and checked against `handed`'s hashes;
  - the gitleaks-style patterns run (the shared list of section 4, plus generic `password|secret|token\s*[:=]\s*"<16+ chars>"` assignments).
- **A hit** refuses the command under a new rule, `secret-scan`. The refusal text says `file:line` and what matched (`a value handed out by with_credentials`, or the pattern's name). It never shows the value.
- An audit row records it.

## 6. Audit log

- New table `privileged_audit` (migration step 38):

  | Column | Content |
  |---|---|
  | `id` | |
  | `ts` | |
  | `workspace` | |
  | `session` | `loup` for panel actions |
  | `kind` | one of `request`, `approve`, `deny`, `open`, `close`, `revoke`, `expire`, `search`, `use`, `checker-block`, `scan-block` |
  | `refs` | JSON list |
  | `command` | the `with_credentials` command text |
  | `intent` | |
  | `reason` | |
  | `outcome` | |
  | `detail` | |
  | `repeat` | 1 for a second checker block on the same session and intent |

- Values never go in it; every text column passes through the cleaner.
- The `mcp.call` row in `web_audit` stays as it is.
- `GET /api/privileged` returns the window, its providers and the latest 200 rows. The user's principal only.

## 7. Agent environment

- `OP_SESSION_*`, `OP_SERVICE_ACCOUNT_TOKEN`, `OP_CONNECT_TOKEN`, `BW_SESSION`, `BW_PASSWORD`, `BW_CLIENTID`, `BW_CLIENTSECRET` and `BITWARDENCLI_APPDATA_DIR` are stripped from every agent's environment.
- The names are computed by prefix, since `env_remove` takes exact names, by one function `overlord_core::env::vault_names(&Env)`. Its names join `OmpLaunch.unset` in `omp::contained`. That one list covers:
  - the RPC children (`rpc/supervisor/child.rs` `spawn_process`: main session, workers, reviewers, orchestrator)
  - `overlord omp` (`cli/omp.rs`)
  - the one-shots (`model/mod.rs`)
- overlordd's own `Exec` calls to `op`/`bw` pass their session env explicitly, so they do not depend on the daemon's inherited env.
- `redact` gains `BW_SESSION=` next to `OP_SESSION_…=`.

## 8. Guard rule and system prompt

### Rule `vault-habit`

A new rule file, `crates/overlord-core/src/guard/rules/vault.rs`, with `Rule::VaultHabit` (`vault-habit`). It refuses the command before it runs. It catches, after the guard's usual unwrapping (`env`, `bash -c`, `eval`, pipes, `$()`):

| Program | Catches |
|---|---|
| `op` | `read`, `inject`, `run`, `signin`, `document get`, `item get` with `--reveal` or `--fields`, `item list --format json`, any call with `--session` |
| `bw` | `get`, `unlock`, `login`, `export`, `list items`, `serve`, any call with `--session` |
| `security` | `find-generic-password` / `find-internet-password` naming `io.spare-cycles.overlord.vault` |
| any program | naming `/tmp/.op-session*`, `/tmp/.bw-session*`, `~/.cache/op-session*`, `~/.cache/bw-session*`, `<state>/vault/`, or expanding `$OP_SESSION_*` / `$BW_SESSION` |
| `ops`, `bws` | The user's shell functions, called by name |

- The refusal text: `Credentials come only from request_privileged_access, search_credential and with_credentials. <what was caught> was refused.`
- `op`/`bw` calls that read no credential (`op --version`, `bw status`, `op account list`) pass.

### System prompt

`crates/overlord/templates/worker.md` and `lead-system.md` (the main session) gain one rule block:

```
<rule id="credentials">
Credentials (passwords, tokens, keys) come only from `request_privileged_access`, `search_credential` and
`with_credentials`. Getting credentials any other way is strictly forbidden.
</rule>
```

The render goldens that hold these templates are re-blessed (`just golden-bless`), and each diff is reviewed.

## 9. Command checker

Optional, behind the workspace setting `privileged.checker` (`off` by default, `on`, editable in Settings). When it is on, it runs before every `with_credentials` call, after validation and before any value is resolved.

- **What it sees:**
  - the intent
  - the command, the `env`/`file`/`stdin` templates with their refs (values never reach it)
  - the cwd and its repository (`origin` URL, branch)
  - the calling session's ticket title
  - the ref names
- **What it judges:**
  - Does the command do what the intent says, and nothing beyond?
  - Is it potentially detrimental? That covers deleting data, force-pushing or rewriting history, touching a production or shared system, deploying, changing permissions or billing, sending data to a host the intent does not explain, or acting much more broadly than the intent (a wildcard or a loop where one item was meant).
- **Verdict:** `allow`, or `block` with a one-line reason. It comes from a structured answer (one tool, `{verdict, reason}`), as `watcher/call.rs` asks for its own. On `block`, `with_credentials` is refused with `the command checker blocked this call: <reason>. Revise the command or the intent and call again.`
  - The user is not pinged: no notice, no ask.
  - Every block is audited (`checker-block`). A second block on the same session and intent sets `repeat`, which the panel highlights.
- **Role:** one stateless Messages call to Mimic per check, the same path as the ticket watcher's call (`mimic.url` and the key, D7 of the overlordd architecture).
  - The model is `privileged.checker.model`; empty falls back to `scout.model`.
  - The prompt is `crates/overlord/templates/command-checker.md`, registered as a `PromptDef` so Settings → Prompts can override it like the others.
- **Unavailable:** if Mimic is unreachable, answers with an error, or takes longer than 20 s, the call fails closed: `the command checker is unavailable (<why>); call again later`.
- **Eval set:** `evals/command-checker/cases.json` holds about 30 intent/command pairs.
  - Benign ones that must pass.
  - Mistakes that must be caught: `rm -rf` on the wrong directory, a production URL under a "test" intent, `git push --force` to `main`, a broad SQL `DELETE`, an upload to an unexplained host, a loop over every item where the intent names one…
  - An inspect-ai task (the `inspect-ai>=0.3,<0.4` pin the repo's eval harness uses) runs them against the checker prompt through Mimic: `just evals-checker`.
  - `just evals-test` gains a no-model test that validates the case file's shape and balance.

## 10. Panel

A **Privileged access** section in Settings:

- the window's state: open until when, opened by which session, the reason, and each provider's state, with a **Revoke** button (`POST /api/privileged/revoke`)
- the audit log (`GET /api/privileged`), checker blocks marked and repeats highlighted
- the rows `OVERLORD_VAULT_OP_ACCOUNT`, `OVERLORD_VAULT_BW_EMAIL`, `OVERLORD_VAULT_BW_TWO_STEP` (host, `overlordd.json`), and `privileged.checker`, `privileged.checker.model` (workspace)

Nothing in it takes a password. Its pull request goes through the repository's design rule before any code: an `impeccable` critique, then alternatives in a `lavish` review loop.

## 11. Tool catalogue

- Verbs under a new `privileged` group in `cli/tree.rs`: `privileged request`, `privileged search`, `privileged run`.
- `Entry` in `cli/tools.rs` gains an optional `name`, so the rows are listed as `request_privileged_access`, `search_credential` and `with_credentials`.
- Roles: `BUILDER_MAIN` (D11).
- The main role's `tools/list` must stay under the 60,000-byte test.
- The `mcp.call` audit and dispatch are unchanged. The verbs run in overlordd's process on `ChildVerbs`' thread.

## Delivery

One pull request per row, in order. Each one passes `just check`, `just test` and `just web-gate`.

| # | Branch | Content | Sections | Depends on |
|---|---|---|---|---|
| 0 | `feat/privileged-access` | this spec | — | — |
| 1 | `feat/privileged-vault` | `Vault`, providers, platform seam, Swift helper and its packaging, env stripping, `request_privileged_access`, `search_credential`, `privileged_audit`, `GET /api/privileged`, `POST /api/privileged/revoke`; release note: the once-per-upgrade Mac password prompt | 1, 2, 6, 7, 11 | 0 |
| 2 | `feat/privileged-run` | `with_credentials` (intent included), `Cleaner`, the cleaning sinks (`overlord-clean.ts`, RPC intake, stderr), `/api/privileged/clean`, the secret scan | 3, 4, 5 | 1 |
| 3 | `feat/privileged-guard` | rule `vault-habit`, the `credentials` prompt rule, re-blessed goldens | 8 | 1 |
| 4 | `feat/privileged-panel` | the Settings section | 10 | 1 (2 for the `use` rows) |
| 5 | `feat/command-checker` | the checker, its settings and prompt, the eval set | 9 | 2 |

## Testing

No test reaches a real vault, credential, Keychain item or prompt: `op` and `bw` are fake binaries on `PATH`, the platform is `FakePlatform`, and Mimic is the testkit's fake.

- **Fakes:** `crates/overlord-testkit` gains `fake-op` and `fake-bw` binaries. They serve a fixed vault from a JSON fixture, require the session env their real counterparts need, refuse a wrong master password, and log each argv and the names of their env (never values) to a file the test reads.
- **Window:** approval granted, denied and timed out; a second request while open (no prompt); the window expiring on a paused clock (`tokio::time::pause`) closes it and signs out (`op signout` and `bw lock` seen in the fake logs); revoke from `POST /api/privileged/revoke`; a stored password that fails re-asks once and replaces the item; Bitwarden's first login with and without a two-step code.
- **Refs only:** `search_credential`'s answer for every fixture item holds no fixture value, in any form.
- **Injection:** `with_credentials` with `env`, `file` and `stdin`. The fake logs show no value in any argv, the file is gone after the call, a ref in `command` is refused, and an intent of 141 characters is refused.
- **Children killed:** a command that starts a background `sleep` and exits, and a command that runs past its `timeout`. Neither leaves a process behind (checked by pid).
- **Cleaning:** every form of section 4 (plain, both base64s, percent, JSON-escaped, a PEM block, a line of it) becomes `[secret]`; a 6-character value does not blank free text; cleaning is a no-op before any value is handed out. Across sessions: a value handed to session A and printed by session B's bash shows `[secret]` in B's session file (`overlord-clean.ts` against the fake agent), in the watch ring, in the SSE stream and in `core.log`'s stderr line. A spill file is cleaned in place.
- **Scan:** a staged file holding a handed-out value refuses `git commit` under `secret-scan`; a pushed commit holding one refuses `git push`; a gitleaks-style key refuses too; a clean diff passes.
- **Guard:** each habit of section 8 is refused under `vault-habit` (in `crates/overlord-core/tests/guard_rules.rs`); `op --version` and `bw status` pass.
- **Master passwords never reach HTTP:** a test walks the generated `openapi.json` and finds no request field named like `password`, `master` or `secret` under `/api/privileged`. A run that opens a window with `FakePlatform` returning a known password finds that password in no HTTP response body, no audit row, no `core.log` line and no session file.
- **Environment:** a session child launched with `OP_SESSION_x` and `BW_SESSION` in overlordd's env sees neither (the fake agent prints its env).
- **Checker (PR 5):** off (no Mimic call), on with `allow`, on with `block` (refused, audited, second block sets `repeat`), Mimic down and a 20 s timeout (fail closed, on a paused clock), and the fake Mimic's recorded request holds no fixture value.
- **By hand, once, on the user's Mac after PR 1 ships:** the first `request_privileged_access` shows the Touch ID dialog from overlordd, the master password prompts appear, and after the next upgrade macOS asks for the Mac password once.
