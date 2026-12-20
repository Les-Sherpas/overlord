# Privileged access: vault grants held by a node

**Superseded on 2026-12-20 (vault cutover):** per-session grants are gone. `credential_grant` and the Mac helper's
`check`, `approve`, `store` and login-Keychain item no longer exist; the node protocol's grant calls stay in
overlord-node/1 as obsolete shapes, never sent and refused by every node. Credentials come from workspace-wide windows
on a vault-only node: `unlock_vault` opens one with Touch ID (the master password sealed to a Secure Enclave key by
`overlord-mac-node vault setup`), or, only where the server's SSH fallback is set up (overlord-ansible
`vault_ssh_keys`), from `ssh overlord-vault@<server>` when no Mac is online; with no fallback, no window opens while
no Mac vault node is online. `search_credential`, `get_credential` and `with_credentials` read through the open window
(design artifact art-kteplztg). What still holds here: the threat model, output cleaning (§6), the secret scan (§7), the agent
environment (§8) and guard rule `vault-habit` (§9, its text naming the window tools).

Status: design approved by the owner on 2026-12-06, made node-held on 2026-12-14 (ticket `node-vault-grants`). The
owner's requirements are fixed: a node holds the vault, the agent asks in one call and waits, Touch ID approves on the
Mac, 1Password and Bitwarden, 1 to 6 hours. The rest is this spec's choice, each with its reason.

## Goal

An agent on the central gets the user's 1Password (`op`) or Bitwarden (`bw`) credentials through three Overlord tools
and no other way:

- `credential_grant(provider?, items, duration?, reason)` asks for a time-boxed grant of named items and waits for the
  answer. overlordd routes it to a node that can grant it; the user approves with Touch ID on that Mac. The grant
  belongs to the asking session alone.
- `search_credential(query, grant?)` returns references of the granted items, never values.
- `with_credentials(command, env|file|stdin, grant?)` runs one command on the central with values filled in memory.

**Threat model: mistakes, not malice.** The goal is to stop a secret from landing where it gets stored or forwarded: a
session file, a log, a commit, the web chat, the model provider's or Mimic's records. Nothing here defends against an
agent that sets out to steal a credential.

**What never moves:**

| Secret | Lives | Never reaches |
|---|---|---|
| the master password | the Mac's login keychain, read by the vault helper after Touch ID; the helper's pipe to the node daemon; `op`'s or `bw`'s stdin | a frame, the central, an agent, argv, a log |
| the vault session (`OP_SESSION_<user>`, `BW_SESSION`) | the node daemon's memory, and the env of the `op`/`bw` it runs | a frame, the central, an agent, argv, a log |
| a credential value | the node daemon's memory while it resolves; one `vault_result` frame; overlordd's memory while one `with_credentials` runs; that command's env, stdin or temporary file | a tool result, a transcript, argv, a log, an audit row |

## Decisions

| # | Decision | Rejected |
|---|---|---|
| D1 | The node holds the vault. It signs in itself, keeps the session in its process, and resolves refs for the central. The central never holds a master password or a session token. | the central runs `op`/`bw` (the server has no Touch ID, and a session made elsewhere is refused there: see [the op session trap](#the-op-session-trap)) |
| D2 | A grant is per provider, host-wide, 1 to 6 hours. A second `credential_grant` while one of the provider is open returns it with no prompt; its deadline stays. The user can revoke it from the panel; it closes by itself at its deadline. | one approval per call; per-session grants |
| D3 | overlordd picks the node: the first online node advertising `vault:<provider>`, ordered by the workspace setting `vault.node-preference` (node names, comma-separated), then by node id. The agent never names a node. | the agent picks; round robin |
| D4 | The master password sits in a login-keychain item only the vault helper reads, and only right after the LocalAuthentication approval it draws in the same process. Touch ID-gated Keychain items are out: [the risk test](#risk-test-a-touch-id-gated-keychain-item) shows they fail under ad-hoc signing. Release builds now sign the helper with a Developer ID; whether that makes them work is an open test (same section), and the design stays as written until it is run. | data-protection keychain with `biometryCurrentSet`; a password in a setting; a web form |
| D5 | Master passwords and the Bitwarden two-step code are typed only into native macOS prompts the helper draws. | the web app; a terminal prompt |
| D6 | `with_credentials` runs on the central, in the calling session's directory: values travel node → central in one frame, held in memory, and go only into the child's env, stdin or a temporary file. | running the command on the node (the agent's worktree is on the central) |
| D7 | Audit rows are `web_audit` rows (`vault.grant`, `vault.search`, `vault.use`, `vault.revoke`, `vault.close`), as `node.exec` writes them: one audit log, no new table. | a `privileged_audit` table |
| D8 | Cleaning (`[secret]`) runs on the `with_credentials` answer and on every tool result of every session, from the first value handed out until overlordd restarts. | no cleaning outside `with_credentials` |
| D9 | A secret scan refuses `git commit` and `git push` holding a value handed out, inside the guard's `tool_call` check. | git hooks in worktrees |
| D10 | Bad habits (`op read`, `bw get`, session files…) are refused by guard rule `vault-habit`. | silent blocking |
| D11 | The tools are the Main and Builder roles'. Reviewers, the orchestrator and documentalists never get them. | every role |
| D12 | The node's `op` runs with `OP_BIOMETRIC_UNLOCK_ENABLED=false`: the CLI's own sign-in with the password the node holds, never the 1Password app's (whose approval the node cannot draw for itself). | the app integration |

## The op session trap

Reported by the owner: a session key that `op signin --raw` printed in his SSH terminal was refused on another machine
(`no active session found for account`). 1Password's manual sign-in "stores your session key encrypted on disk and the
random wrapper key used in the environment of the current shell"
([docs](https://developer.1password.com/docs/cli/sign-in-manually)).

`scripts/vault/op-session-probe.sh`, run on the owner's laptop node through `node exec` on 2026-12-14 (Overlord
10.17.0, op 2.42.0; he typed the password in the dialog), signed in, then ran `op whoami` in four places:

| Where | Result |
|---|---|
| a sibling of `op signin` (the node's layout) | ok |
| a grandchild through `sh -c` | ok |
| a launchd job, outside the node daemon's tree | ok |
| a sibling, after `op signout --account <uuid>` | **still ok** |

So:

1. The session is bound to the machine that signed in (its `op` config), not to a process tree. The node signs in
   itself, which is the fix for the owner's report; `op` may run anywhere on the node.
2. Any process on the node that knows the token can use it. The token therefore lives only in the node daemon's
   memory and reaches an `op` child only in that one call's environment: never a file, argv, a long-lived child's
   env, or a frame.
3. **`op signout` does not invalidate the token** (op 2.42). A grant's end is enforced by the node: it refuses every
   call on a closed grant, stops the keepalive and drops the token, which nobody else holds; 1Password expires the
   session after 30 idle minutes. The node still runs `op signout` at the close, best effort. The panel says the node
   *drops* its session, never that 1Password revoked it.
4. **`op whoami` is no keepalive.** Grant `01M9WGA1W54F29ZR5EAZKP3FV6` on the owner's laptop (2026-12-15, op 2.42,
   `web_audit`): last use 09:28:46 UTC, then `op item list` refused at 10:04:36 "You are not currently signed in",
   while the node stayed linked throughout (overlordd's journal: linked 09:24:50, no unlink before 11:30) and its
   `op whoami` keepalives at 09:35, 09:45, 09:55 and 10:05 all passed (a failed one closes the grant, and the central
   still held it at 10:05:08). So `op whoami` neither counts as activity for the 30-minute idle expiry nor sees the
   session gone, whatever a 1Password employee wrote in 2022
   ([thread](https://www.1password.community/developers-69/how-to-check-if-a-session-is-active-feature-request-11367),
   where a user reports the same as here). The keepalive is `op vault list --cache=false`, a call 1Password answers.
   Not yet seen on the real vault: that it resets the idle timer.

## Risk test: a Touch ID-gated Keychain item

Probe run on the user's Mac on 2026-12-06: a Swift binary signed ad hoc (`codesign --sign -`, how Overlord signs
everything; no Developer ID, no entitlements) called:

- `SecItemAdd` with `kSecUseDataProtectionKeychain` and `SecAccessControl(.biometryCurrentSet)` → **`-34018` "A
  required entitlement is not present"**. Nothing was created.
- `LAContext.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics)` → **true**.

So the master passwords sit in ordinary **login-keychain** generic-password items: service
`io.spare-cycles.overlord.vault`, account `1password` or `bitwarden`. The helper creates them, so macOS trusts only the
helper in the item's ACL. The helper reads one only inside `approve`, after the approval it draws.

**Signing.** A release signs the helper with the Les Sherpas Developer ID Application identity (team `2A799699M5`),
identifier `io.spare-cycles.overlord.vault-helper`, hardened runtime, secure timestamp
(`packaging/release/vault-helper.sh`, run by `release.yml` with the secrets `MACOS_SIGNING_P12` and
`MACOS_SIGNING_P12_PASSWORD`). Its designated requirement (`codesign -dr -`) is then that identifier and that team's
Developer ID certificate, the same at every release, and the item's ACL and partition list (`teamid:2A799699M5`) still
match it after an upgrade. So the "Always Allow" given once stays valid. An ad-hoc helper (a pull request's or a dev
build's, or a release whose secrets are missing) has a new code identity at every build: on the first read after an
upgrade macOS asks once for the Mac password. The first upgrade from an ad-hoc helper to a signed one asks once too.

**Open test: a Touch ID-gated item under Developer ID.** The `-34018` above is the missing
`keychain-access-groups` entitlement, which an ad-hoc binary cannot carry. A Developer ID binary can carry one, but
macOS lets a bare executable use that restricted entitlement only when a provisioning profile authorizes it, and a
bare Mach-O cannot embed a profile. So the probe must be run again before D4 changes: the helper, signed as a release
signs it, with and without a `keychain-access-groups` entitlement of `2A799699M5.io.spare-cycles.overlord.vault`,
calling the same `SecItemAdd`. If it succeeds, a data-protection item with `.biometryCurrentSet` could replace the
login-keychain item and its ACL. Until then the design does not change.

## 1. Capabilities

A node advertises what it can grant in each `load` (every 15 s, and once at connect), as `capabilities`:
`vault:1password`, `vault:bitwarden`. It advertises one only when all hold:

| | 1Password | Bitwarden |
|---|---|---|
| CLI | `op` on the node daemon's `PATH` | `bw` on the node daemon's `PATH` |
| account configured | `op account list --format json` (with `OP_BIOMETRIC_UNLOCK_ENABLED=false`) names exactly one account, or the node setting `OVERLORD_VAULT_OP_ACCOUNT` names one of them | `bw status` in the user's own data dir names a `userEmail` (its `serverUrl` too, for a self-hosted server), or the node's own data dir is logged in |
| approval | the vault helper says Touch ID is available (`overlord-vault-helper check`) | same |

The node probes when it starts and every 5 minutes after, and its `load` carries the last probe. The central shows
them on the node record (`node list`'s `capabilities`, and the panel's vault pane). A node with no helper (Linux, a
Mac build without it) advertises none.

The `load` also carries the node's open grants (`grants`, no secret in them), so a central that restarted learns them
again within one heartbeat.

## 2. `credential_grant`

`credential_grant(provider?, items, duration?, reason)`, verb `credential grant`:

1. `items`: 1 to 16, each 1 to 200 characters: an item's title or id (`GitHub`), or for 1Password a vault's name or id,
   `/`, and an item's title or id (`Private/GitHub`). A ref of an item (`op://Private/GitHub/token`, `bw://<id>/password`)
   names that whole item: the central and the node keep it as `Private/GitHub` (`<id>`), each item once, and that is
   what the approval shows and the grant reports. `duration`: `5m` to `360m` in minutes, or `1h` to `6h` in whole
   hours; default `15m`. `reason`: 1 to 200 characters. `provider`: `1password` or `bitwarden`; none means either.
   Anything else is refused before any node is asked.
2. The grant belongs to the caller as the central authenticated it: the session, or `user` from the user's shell; never
   a tool argument. A grant of that caller and provider already open (any provider when none is named) whose items
   cover every item asked (equal ignoring case and surrounding spaces) goes back to its node, which returns it as it
   is, `reused: true`, with no prompt, once its vault session's keepalive passes; one whose keepalive fails closes
   `failed` with every grant on that session, and the node asks the user for a new one. Another session's grant, or a
   wider scope, asks the user again.
3. The node: among the nodes the central links, online (a `load` within 45 s) and advertising `vault:<provider>`
   (with no provider: either; the provider is then the node's first in `1password`, `bitwarden`), the first by
   `vault.node-preference`, then by node id. None: refused, naming each enrolled node and why it does not qualify
   (`laptop: offline`, `build: no vault:1password`).
4. The central sends `vault` `grant` on that node's uplink and blocks until its `vault_result`, at most 180 s (the
   node's 120 s for the user, then the sign-in).
5. Refusals, each naming the node: `the user refused the approval on <node>`; `the approval on <node> was cancelled`;
   `no answer on <node> within 120 s`; `<node> could not sign in to <provider>: <why>`; the node going offline or not
   answering in 180 s.
6. Answer: `{grant, node, provider, items, opened_ts, until_ts, reused, how}`, where `how` says how to search the
   granted items, run with their refs, and that another item needs a new `credential_grant`.

## 3. The grant on the node

`crates/overlord/src/node/node_vault/`. Every state lives in the node daemon's process and is lost when it stops; a
stop signs every grant out first.

### Opening

On `vault` `grant {provider, duration_s, reason, session, items}`:

1. A duration out of 300 to 21600 s, no session, no items (a central predating item scope), too many items or an empty
   reason: `refused` `invalid`, before any prompt.
2. A grant of the provider already open for the same session, covering every item asked, with refs left, before its
   `until_ts`: its vault session's keepalive runs; passed, answered `granted` with it, `reused: true`; failed, every
   grant on that session closes `failed` and the grant goes on below.
3. The helper's `approve`, at most 120 s, with three lines the node writes: `unlock <Provider> for <duration>` (macOS
   puts the helper's name before it; `1Password`/`Bitwarden`, `1 hour 30 minutes`), `Requested by <session>:
   “<reason>”` and `Items: <items>`. The session, items and reason come from the central: each control or
   bidirectional formatting character (a newline included) becomes a space, so none adds a line, curly double quotes
   become straight, and the shown reason is cut at a word to 60 characters with `…` (the grant keeps it whole, up to
   200). It draws Touch ID (the Mac password where Touch ID is off) and,
   approved, reads the master password item. Denied, cancelled or timed out: `refused` (`denied`, `cancelled`,
   `timed_out`). A grant of the same provider already open lends its signed-in vault session once its keepalive passes:
   no sign-in, and the session signs out when the last grant sharing it closes. A dead one closes its grants (`failed`)
   and the node signs in anew. The node never signs in without this approval: the helper reads the stored password only
   after Touch ID (the Keychain item itself carries no biometric access control: see
   [the risk test](#risk-test-a-touch-id-gated-keychain-item)).
4. No item yet: the helper's `ask` draws a native password prompt (`Your <Provider> password`);
   cancelled is `refused` `cancelled`.
5. Sign in (below). A stored password that fails is asked once through `ask` and retried once. A password that signs
   in is stored (`store`) when it did not come from the item.
6. The password string is dropped once the sign-in returns. The grant: an id (ULID), the provider, the session token,
   `opened_ts`, `until_ts`, the asking session, its items and reason, and a count of refs resolved.
7. Timers: `until_ts` on the wall clock closes it (`expired`); its timer runs on the monotonic clock, which a Mac's
   sleep stops, so every `search` and `resolve` checks `until_ts` too. 1Password gets its keepalive every 10 minutes
   until then, never past it (it drops a session after 30 idle minutes). A keepalive that fails closes every grant on
   the vault session (`failed`), and so does a `search` or `resolve` that 1Password answers "You are not currently
   signed in" or "session expired": that call is refused `no_grant`, "grant <id> expired on <node>", and the central
   says to call `credential_grant` again.

| | 1Password | Bitwarden |
|---|---|---|
| sign in | `op signin --account <user uuid> --raw`, password on stdin; the token is its trimmed stdout | data dir `BITWARDENCLI_APPDATA_DIR=<node state>/vault/bw` (0700; never the user's). Logged out: `bw config server <url>` when the user's names one, then `bw login <email> --passwordenv OVERLORD_BW_PASSWORD --raw`; a two-step demand: the helper's `ask` for the code, then the same with `--method <OVERLORD_VAULT_BW_TWO_STEP, default 0> --code <code>`. Logged in: `bw unlock --passwordenv OVERLORD_BW_PASSWORD --raw`. Then `bw sync` |
| session env | `OP_SESSION_<user uuid>` | `BW_SESSION` |
| keepalive | `op vault list --account <uuid> --cache=false` every 10 min, and before a grant is reused | none |
| close | `op signout --account <uuid>` | `bw lock` |

Every `op`/`bw` runs as a direct child of the node daemon, with an explicit env (`PATH`, `HOME`, `TMPDIR`,
`OP_BIOMETRIC_UNLOCK_ENABLED=false`, the session variable, `BITWARDENCLI_APPDATA_DIR`), the password only on stdin or
in `--passwordenv`'s variable, never argv. Their stdout is parsed in memory and never logged; their stderr reaches an
error text only cut to 300 characters.

### Whose calls

`search`, `resolve` and `revoke` carry the calling `session`, which the central fills from the authenticated caller
(the panel's revoke names the grant's own session). The central refuses before sending a call naming a grant of
another session; the node refuses it again, `no_grant` as for a grant not open, and a call with no session (a central
predating session binding) `invalid`.

### Closing

At the deadline, on `vault` `revoke` (the panel), on a failed keepalive, once it has resolved 256 refs, or when the
node daemon stops: the node refuses every later call on the grant, the close command runs unless another open grant
shares the vault session (best effort: `op signout` leaves the 1Password token
valid until its 30-minute idle expiry, see [the op session trap](#the-op-session-trap)), the token is dropped, and the node sends `vault_result` `closed {grant, why}` (`expired`, `revoked`,
`failed`, `stopped`, `exhausted`) unprompted. The central forgets the grant on it, and at its `until_ts` in any case.

### The helper: `overlord-vault-helper`

Swift, `docker/server/mac-node/overlord-mac-helper.swift` (Rust's `unsafe` ban rules out calling LocalAuthentication from Rust).
`packaging/release/vault-helper.sh` builds it with `swiftc -O` and signs it (Developer ID in a release, ad hoc
otherwise: [signing](#risk-test-a-touch-id-gated-keychain-item)); `packaging/release/build.sh` installs it as
`<tree>/bin/overlord-vault-helper`; the node finds it next to its own executable. One subcommand per run:

| Subcommand | Does | Exit |
|---|---|---|
| `check` | `LAContext.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics)` | 0 available, 4 not |
| `approve --reason <text> --timeout <s> --item <1password\|bitwarden>` | `evaluatePolicy(.deviceOwnerAuthentication)`; approved, reads the item | 0 and the secret on stdout; 3 approved, no item; 1 denied or cancelled; 2 timed out; 4 unavailable |
| `ask --title <text> --kind <password\|code> --timeout <s>` | an `NSAlert` with an `NSSecureTextField` | 0 and the text on stdout; 1 cancelled; 2 timed out |
| `store --item <…>` | creates or replaces the item from stdin | 0 |
| `confirm --title <text> --timeout <s>` | an `NSAlert` holding the full text from stdin in a scrollable, selectable, monospace text view, Deny (default) or Approve; Approve, then `evaluatePolicy(.deviceOwnerAuthentication)`. The node's confirm of a `node exec` off its allowlist and of an approved machine change | 0 approved; 1 denied or cancelled; 2 timed out; 4 unavailable |

Secrets and a confirm's text travel only on its stdin and stdout pipes. Its argv holds titles, reasons and item names
only.

## 4. `search_credential`

`search_credential(query, grant?)`, verb `credential search`. `grant` defaults to the caller's only open grant; with
several open, it is required; another session's grant counts as not open. Refused with no open grant: `no vault grant
is open: call credential_grant first`.

Only the grant's items are listed and read: an item the grant does not cover is never fetched.

On the node:

- 1Password: `op item list --format json`, matched on the title, then `op item get <id> --format json` for each
  candidate to learn its field labels and types.
- Bitwarden: `bw list items --search <query>`.
- The JSON is parsed in the node daemon; every value is dropped before the answer is built.
- An exact title match, case-insensitive, returns only that item; otherwise up to 10 items, by how well they match.

Answer, refs only:

```json
{"grant": "01J…", "items": [{"provider": "1password", "vault": "Private", "item": "GitHub", "id": "abc…",
  "fields": [{"label": "token", "type": "concealed", "ref": "op://Private/GitHub/token"}]}]}
```

- 1Password refs are secret references `op://<vault>/<item>/<field>`; the vault or item id replaces a name holding `/`
  or shared by several items. A one-time password field (type `otp`) resolves to its current code: the node reads it
  with `?attribute=otp`, never handing out the `otpauth://` seed.
- A ref may hold spaces (`op://Loup/AWS - Sherpas/one-time password`), never a newline, tab or brace.
- Bitwarden refs are `bw://<item id>/<field>`, the field one of `username`, `password`, `totp`, `notes`, `uri`, or a
  custom field's name.
- A `resolve` reads only refs of the grant's items (`refused` `out_of_scope` otherwise, nothing read): the ref's vault
  and item segments match one of its items, or name an item a search of the grant found (by its title, id or ref
  segment). A Bitwarden ref names its item by id, so its item is in scope once named by id or found by a search. A
  grant resolves at most 256 refs over its life; the resolve past that is `refused` `exhausted` and the grant closes.

## 5. `with_credentials`

`with_credentials`, verb `credential run`:

| Argument | Required | Meaning |
|---|---|---|
| `command` | yes | the command line, run by `/bin/bash -c` |
| `env` | no, repeated | `NAME=<template>`: the filled template becomes the variable |
| `file` | no, repeated | `NAME=<template>`: the filled template goes into a temporary file whose path becomes `$NAME` |
| `stdin` | no | a template fed to the command's stdin |
| `grant` | no | as for `search_credential` |
| `cwd` | no | default: the calling session's own directory, its working directory as the session host last recorded it (a ticket session's worktree), else the directory it starts in |
| `timeout` | no | seconds; default 300, at most 540, under omp's 10-minute tool-call deadline |

- A **template** is text in which `{{op://…}}` or `{{bw://…}}` marks a value; an `env` or `file` entry whose whole
  value is one ref may name it bare: `GH_TOKEN=op://Private/GitHub/token`; a `{{…}}` ref ends at `}}`, a bare one is
  the whole value. Every ref must be of the grant's provider.
- `command` holding a ref or a value handed out is refused: `refs go in env, file or stdin, never in the command`.
- `command` running an output transform (`rev`, `xxd`, `od`, `hexdump`, `base64`, `cut`, `tr`, `sed`, `awk`, `fold`,
  `iconv`, `openssl`, a compressor, `split`, `dd`…), directly, after assignments (`A=1`, `A+=1`), behind a wrapper or
  inside a shell's text (`bash -o pipefail -c`, `mksh -c`, `fish --command=`; every operand of a shell given `-c` is
  read as text), or that does not parse, is refused: the cleaner matches literal forms only, so a command that
  re-encodes its output is not run.
- Steps:
  1. Validate; at least one ref.
  2. Send `vault` `resolve {grant, refs}` to the grant's node. It answers `resolved` with each ref's value (`op read
     <ref>`, or the field out of `bw get item <id>`), or `refused` naming the ref it cannot read. A value is bytes: one
     that is not UTF-8 (a binary file attachment, a DER certificate) also travels as `value_base64`, its exact bytes.
  3. The values join the cleaner (section 6) before the child starts; a binary one by its base64 and its text with
     each invalid sequence replaced.
  3b. `file` and `stdin` get each value's bytes as they are. An `env` entry whose value is not UTF-8 or holds a NUL is
     refused, naming the variable and the ref: no environment variable carries it.
  4. Spawn `/bin/bash -c <command>` in its own process group, in `cwd`. Its env is overlordd's less the vault names
     (section 8), plus the filled `env` entries and the `file` paths; temporary files go in a fresh 0700 directory.
  5. Collect stdout and stderr, the first 1 MiB of each.
  6. When it exits or times out: SIGTERM the group, 2 s, SIGKILL; the temporary directory is removed; the values
     are dropped.
- Answer: `{exit_code, signal, timed_out, stdout, stderr, stdout_truncated, stderr_truncated}`, cleaned. The filled
  templates are never returned.

## 6. Output cleaning

`overlord_core::clean::Cleaner`, one in overlordd, fed every value handed out.

- **Forms of a value v**, matched longest first: v; standard and URL-safe base64 of v, padded and unpadded; its
  percent-encoding; its JSON-escaped body; for a value with line breaks, the `\n`-escaped value and each line of at
  least 16 characters.
- A value shorter than 8 characters is not matched in free text (a PIN must not blank every `1234`); it still counts
  for the refusal that keeps values out of `command`.
- Also matched: the reversed value, the hex of its bytes (both cases), and the base64 of the value after a 1 or 2 byte
  prefix (the characters that depend on the value alone).
- Every match becomes `[secret]`.
- Masking is defence in depth, never the boundary: it knows literal forms only. The boundary is that a grant needs a
  Touch ID approval and that `credential run` refuses a command that transforms its output.
- Active from the first value handed out until overlordd restarts; before that it changes nothing.

Where it runs:

| Sink | Where |
|---|---|
| `with_credentials` answer | in the verb, before its output |
| every tool result of every session (session file, provider request, Mimic) | omp extension `extension/overlord-clean.ts` on `tool_result`: while `GET /api/vault/clean` says cleaning is active, it posts the result's text to `POST /api/vault/clean` (session bearer) and patches `content` with the answer. Unreachable overlordd, or an answer it cannot read: the text blocks are replaced by a placeholder saying the result was withheld, with one warning per outage (it fails closed) |
| audit rows, refusal texts | through the cleaner (they carry no value by construction) |

## 7. Secret scan before a commit or push

The guard (`overlord guard check`, run by `overlord-merge-guard.ts` on every `tool_call`) reads `git` commands. For
`git commit` and `git push` in a session, while cleaning is active, it calls `POST /api/vault/scan {cwd, kind}`.
overlordd reads the change in that `cwd` (commit: `git diff --cached`; push: `git log -p HEAD --not --remotes`, the
commits no remote-tracking ref holds, so lines the remote's default branch or the branch's own remote head already has,
such as those a rebase onto main carries, are never scanned again) and checks every added line against the cleaner.
Every value a grant resolved counts, whatever its vault field type. An added line whose every matching form already
occurs in the base version of the same file is no hit (`git show <base>:<file>`). The base, for a commit and a push
alike, is the tip of `origin`'s default branch as the remote reports it (`git ls-remote --symref origin HEAD`), used
only when the checkout already holds that commit; never a local ref (`origin/HEAD`, `origin/main`, `HEAD`), which the
session can move. No `origin`, an unreachable remote or an unfetched tip: no base, every hit stands. A value absent
from that file, present only in another file of the base, or only on a branch the session pushed, still hits.
Accepted risk: a value already in a file on the default branch is silently re-pushable inside that same file, and a
value an earlier unscanned commit planted there (before cleaning was active, or pushed outside the guard) is no longer
flagged in that file (a public login a grant once handed out as a username field, repeated across
`machine-credentials.yaml`, was refused on every new entry). `origin`'s URL is the checkout's own config: a session that
repoints it to a repository it controls chooses the base, as it already chooses the push target; this exemption is
therefore only as strong as the guard's refusal to plant a value in such a repository first (this scan on every push,
and the rules on writes outside `git`, such as `gh api .../contents`). A hit refuses the command under rule
`secret-scan`, naming `file:line`, never the value; it writes a `vault.scan` audit row.

The answer's `scanned` says what was read: `change`, `cleaner_off`, `no_checkout` (`cwd` missing, or neither it nor a
directory above it holds `.git` or a bare repository: git itself refuses the command there, and a line that runs
`git init` before `git commit` is checked before the repository exists) or `no_commit` (a push whose `HEAD` is unborn
pushes nothing); the last three carry no hit and let the command run. A checkout git cannot read, or a change it
cannot read, answers 409; that, a 5xx, an unreachable or timed-out overlordd leave the scan undone, and outside the
main session the guard then refuses the commit or push under `guard-unavailable`, naming why. The scan reads the
checkout as it is when the guard checks the call: a commit or push that an earlier part of the same command line
prepares (`git add` then `git commit`) is not scanned for that part.

## 8. Agent environment

`OP_SESSION_*`, `OP_SERVICE_ACCOUNT_TOKEN`, `OP_CONNECT_TOKEN`, `BW_SESSION`, `BW_PASSWORD`, `BW_CLIENTID`,
`BW_CLIENTSECRET` and `BITWARDENCLI_APPDATA_DIR` are stripped from every agent's environment and from
`with_credentials`' children (`overlord_core::env::vault_names`, joining `OmpLaunch.unset`).

## 9. Guard rule and system prompt

Rule `vault-habit` (`crates/overlord-core/src/guard/rules/vault.rs`) refuses before it runs, after the guard's usual
unwrapping:

| Program | Catches |
|---|---|
| `op` | `read`, `inject`, `run`, `signin`, `document get`, `item get` with `--reveal` or `--fields`, any call with `--session` |
| `bw` | `get`, `unlock`, `login`, `export`, `list items`, `serve`, any call with `--session` |
| `security` | `find-generic-password` / `find-internet-password` naming `io.spare-cycles.overlord.vault` |
| `overlord-vault-helper` | any call |
| any program | expanding `$OP_SESSION_*` / `$BW_SESSION` |
| any command | setting `OP_SESSION_*` / `BW_SESSION`, whatever the value (a literal, `$(cat file)`): a prefix assignment, `export`, `declare`, `typeset`, `local`, `readonly`, `set`, `env`/`sudo`/`doas VAR=…`, `read`/`mapfile`/`readarray` into it, `printf -v` |
| eval code | writing `OP_SESSION_*` / `BW_SESSION` into an environment: `os.environ[…] =`, `process.env.X =`, a key of an `env` dict or object, `update`/`setdefault`/`Object.assign`, `putenv`/`setenv` |

The refusal: `Credentials come only from credential_grant, search_credential and with_credentials. <what was caught>
was refused.`, a set variable shown `NAME=…`, never its value. `op --version`, `op account list`, `bw status`,
`unset BW_SESSION`, `env -u BW_SESSION …` pass.

For any session but the main one the guard also refuses, before it runs (`overlord-core/src/guard/rules/`):

| Rule | Refuses |
|---|---|
| `mcp-action` | an MCP tool (`mcp__<server>_<tool>`, not of `overlord`, `lsp`, `hindsight`, `agent_mail`) whose name holds a merge, deploy, sync, execute, send, delete, publish… word |
| `gh-admin` | a `gh` subcommand or GitHub API write outside the worker allowlist (rulesets, protection, environments and deployment approvals, secrets, dispatches, releases, `gh auth switch\|login\|refresh\|logout\|setup-git`, unknown extensions) |
| `git-control-write` | a write (redirection, `tee`, `cp`, `write`/`edit`, eval code) to `.git/hooks`, `core.hooksPath`, `.git/config`, `~/.gitconfig`, `~/.config/{git,gh}`, `~/.ssh`; a `git config`/`git -c` key that names a command |
| `opaque-script` | a script the guard cannot read (missing, over 64 KiB, written by the same line from unknown text), `bash <(…)` of a program's output, a pipe into a shell, an unknown wrapper |
| `guard-unavailable` | a call naming `git`, `gh`, `hub`, `curl`, `wget`, an HTTP client or `overlord` while the checker cannot answer, a `bash` call with no command, a commit or push whose secret scan could not run |

For every session: `git-config-injected` also covers `HOME`, `XDG_CONFIG_HOME`, `GIT_EXEC_PATH`, `GIT_TEMPLATE_DIR`,
`GH_CONFIG_DIR` and `GH_HOST` set by a command (not the session's inherited value), and the API classifiers protect the
repository's real protected branches and default branch, as overlordd reads them from GitHub (`guard facts --protected`).

`worker.md` and `lead-system.md` gain:

```
<rule id="credentials">
Credentials (passwords, tokens, keys) come only from `credential_grant`, `search_credential` and
`with_credentials`. Getting credentials any other way is strictly forbidden.
</rule>
```

## 10. Panel

Settings → **Vault**: each node's vault capabilities and online state, each open grant (provider, node, asking
session, reason, until when) with a **Revoke** button. `GET /api/vault` answers it; `POST /api/vault/grants/{grant}/
revoke` revokes, the user's web session only (`user_only`), audited. Nothing in it takes a password. The workspace
setting `vault.node-preference` sits in Settings → Capacity with the other node settings.

## 11. Protocol (`overlord-node/1`, additive)

| Direction | `t` | Body |
|---|---|---|
| node to central | `load` | gains `capabilities: [string]` and `grants: [{grant, provider, session, items, reason, opened_ts, until_ts}]`, both absent from an older node |
| central to node | `vault` | `{request, call}`, `call` one of `grant {provider, duration_s, reason, session, items}`, `search {grant, query, session}`, `resolve {grant, refs, session}`, `revoke {grant, session}`. Sent only to a node whose `load` advertises the provider |
| node to central | `vault_result` | `{request, answer}`, `answer` one of `granted {grant info, reused}`, `found {items}`, `resolved {values: [{ref, value, value_base64?}]}` (`value_base64` only for bytes that are not UTF-8), `revoked {grant}`, `closed {grant, why}` (unprompted, `request` none), `refused {code, detail}` with `code` one of `denied`, `cancelled`, `timed_out`, `unavailable`, `sign_in_failed`, `no_grant`, `bad_ref`, `out_of_scope`, `exhausted`, `busy`, `invalid`. `session` and `items` are new after 10.20: a node refuses a call without them `invalid`, so a node and a central of earlier releases do not grant each other |

A `resolved` frame is the only frame that carries a value. The node's outbox holds frames in memory only, and the
central never logs a frame's body.

## 12. Tool catalogue

- Verbs under a `credential` group in `cli/tree.rs`: `credential grant`, `credential search`, `credential run`.
- `Entry` in `cli/tools.rs` gains an optional `name`: the rows are `credential_grant`, `search_credential` and
  `with_credentials`.
- Roles: `BUILDER_MAIN` (D11).

## Testing

No test reaches a real vault, Keychain item or prompt.

- **Fakes:** fake `op` and `bw` shell scripts serve a fixed vault, require the session env their real counterparts
  need, refuse a wrong master password, and log each argv and the names of their env (never values) to a file the test
  reads. The platform is `FakePlatform` (approve, deny, cancel, time out, hold a stored password or none).
- **Capabilities:** advertised with CLI, account and approval; each missing one drops it.
- **Routing:** preference then node id; offline and incapable nodes skipped; no capable node, refused, cancelled,
  timed out (paused clock), node gone mid-call: each error names why; an open grant returns with no prompt.
- **Lifecycle:** open, keepalive (`op vault list` seen on a paused clock, none at or past the deadline), revoke, expiry
  (`op signout` and `bw lock` seen in the fake logs; a call past `until_ts` on the wall clock), a stored password that
  fails re-asks once and replaces the item.
- **Session dropped mid-grant:** the fake `op` loses its session (1Password's idle expiry): `search` and `resolve` are
  refused `no_grant` "expired on the node" with no op error, the grant closes `failed`, and `credential_grant` asks the
  user again rather than returning it, also while the central still lists it.
- **Refs only:** `search_credential`'s answer holds no fixture value.
- **End to end:** `credential_grant` → `search_credential` → `with_credentials` with `env`, `file` and `stdin` across a
  linked fake node; the fake logs show no value in any argv; the file is gone after the call; a ref in `command` is
  refused; the output is cleaned; nothing in a tool result, audit row or log carries a value.
- **Never the server:** no frame from central to node, and no audit row, carries the master password or the session
  token.
- **By hand, once, on the owner's laptop node:** one real 1Password grant (he approves the Touch ID prompt).

## Delivery

One pull request, `feat/node-vault-grants`: this spec, the protocol, the node vault and its helper, the central's
verbs, routing, cleaning, scan, guard rule, prompt rule and panel pane. The optional command checker of the first
version of this spec is not part of it.
