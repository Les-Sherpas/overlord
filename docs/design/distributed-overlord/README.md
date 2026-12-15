# Distributed Overlord: a central Overlord with remote nodes

Status: approved by the owner on 2026-12-11. Decisions with their reversal are in [decisions.md](decisions.md);
implementation tickets are in [plan.md](plan.md); the one-page summary is
[docs/reports/2026-12-11-distributed-overlord.md](../../reports/2026-12-11-distributed-overlord.md).

## 1. What exists today (verified in the repository and in omp 19.x sources)

| Piece | Where | What it gives the design | What it does not give |
|---|---|---|---|
| Overlord server mode | `docker-compose.yml`: `overlord`, `tailscale`, `vigie` (profile), Mimic at `OVERLORD_MIMIC_URL` | An always-on central on a server, on the tailnet, with model calls through Mimic | Any second machine. Every session runs in this one container |
| Session host seam | `crates/overlord/src/session_host.rs` (`SessionHost`, `RpcHost`, `SessionPane`, `home_id`, `cwd`) and `rpc/backend.rs` (`trait Backend`, incl. `move_session`) | One session = one contained omp `--mode rpc-ui` child, addressed by name. The board and chat read it through this seam | A child on another machine. The seam is in-process |
| Session host store | `rpc/hosting.rs`, `session-host.json` | Children are kept across an overlordd restart and resumed | Anything across hosts |
| Mesh unit | `crates/overlord/src/mesh.rs`, `AGENTS_CAP = 3` | overlordd is a peer of the local omp daemon: it tells a session a notice as an IRC message from `overlord` | Reaching a daemon on another host: the mesh is a Unix socket |
| Signed webhook precedent | `crates/overlord/src/vigie/sign.rs` | HMAC-SHA256 `v1=` signature over `timestamp.id.body`, 300 s skew, pinned test vectors shared by two repositories. This is the existing typed, signed inter-service channel | A channel that a node opens outward |
| omp daemon | `packages/coding-agent/src/daemon/protocol.ts` | One daemon per user; JSONL control protocol, `DAEMON_PROTOCOL_VERSION = 1`, `caps` per module kind, `open`/`attach`/`register`/`logs`. | Cross-host use. `OMP_DAEMON_TCP` makes it listen on **loopback** TCP only. A remote host's daemon is always reached through that host |
| omp auth broker and gateway | `omp://auth-broker-gateway.md` | Broker is the only writer of OAuth refresh tokens. Gateway is a forward proxy: clients get provider responses, never the access token. `OMP_AUTH_BROKER_URL` selects broker mode | Nothing for a node by itself; Mimic already plays this role for Overlord (hub mode) |
| omp session resume | `omp://session-operations-export-share-fork-resume.md` | A session file re-opens in place in protocol modes; a missing recorded cwd is re-rooted with `moveTo`. `open_session` in RPC | Moving a live process |
| Vigie to-do hand-off and merge slots | `crates/overlord/src/vigie/handoff.rs`, `docs/design/2026-12-08-merge-slots.md` | Central-owned state that a remote session must reach through the central | n/a |

Two findings change the design:

1. **omp has no cross-host daemon.** A node must run its own omp daemon on its own machine, and the central drives it
   through the node's overlordd. The central never opens a socket into another machine's omp.
2. **overlordd already is the thing to replicate.** Its session host, its `Backend` seam, its mesh peer and its
   store are per-state-dir. A node is the same overlordd binary started in node mode, with an uplink to the central
   instead of a board of its own. No second session engine is built.

## 2. Requirements (the owner's words, made testable)

- R1. One always-on central Overlord on a server. Remote nodes (headless overlordd on other machines) take work from it
   with no change in how the user talks to it.
- R2. "Overlord, install Homebrew on my laptop": the central runs a sub-agent **on the laptop** and manages it like any
   agent: a row on the board, chat, merge slots through the central, logs back to the central.
- R3. "Overlord, run this huge refactoring": the central picks the server for a long task that must not stop.
- R4. Repositories and worktrees live under the central's home. Nodes hold replicas, so sessions and processes can move
   between machines.
- R5. Every boundary is typed and deterministic (JSON Schema, generated types), versioned; a breaking change is a major.
- R6. omp does what omp already does. Forked tools (omp, lavish) are augmented, not modified.
- R7. A user who never adds a node sees no change.

## 3. Topology and trust

```
            tailnet (Headscale, WireGuard)
 +-----------------------------------------------------+
 |  central (server, always on)                        |
 |  overlordd  -- board, tickets, merge slots, DB      |
 |     | session host -> omp rpc children (server)     |
 |     | node registry, placement, replicas            |
 |     | Mimic hub (model calls)                       |
 +-----^-----------------------------^-----------------+
       | node opens, outbound (WSS) | node opens, outbound
 +-----+-----------+        +--------+-----------+
 | node: laptop    |        | node: build box     |
 | overlordd --node|        | overlordd --node    |
 | omp daemon (own)|        | omp daemon (own)    |
 | replicas        |        | replicas            |
 +-----------------+        +---------------------+
```

- **Central** is the single source of truth: database, board, tickets, merge slots, placement, approvals, the node
  registry. A node has no board of its own.
- **Node** is `overlordd --node <central-url>`: same binary, same session host and `Backend` seam, plus an uplink. It
  runs its own omp daemon and its own omp children. It is a worker, never an authority.
- **Enrollment** (decision D1): the central issues a one-time code (`overlord node enroll`, valid 15 minutes, single
  use). The node generates an Ed25519 key pair on its disk and posts the code and its public key over the tailnet URL.
  The central stores the public key against a node id and a human name. The code is never reused. The enrollment
  reply carries the central's own long-term Ed25519 key (`central_key`, kept 0600 in the central's state dir as
  `central-key`), which the node pins in `node-identity.json`.
- **Identity of both ends on every connection** (the sealed handshake, `node::channel`): the central offers a fresh
  challenge, a fresh ephemeral X25519 key and its long-term key; the node refuses a key other than the one it pinned,
  answers with its own ephemeral key and its signature over the transcript (node id, challenge, both ephemeral keys,
  central key); the central checks it against the node's enrolled key and answers with its own signature over the
  same transcript, which the node checks against the pinned key. Both derive one AES-256-GCM key per direction with
  HKDF-SHA256 from the X25519 secret and the transcript, and every later message both ways is sealed, its nonce a
  per-direction counter: a message tampered with, replayed, reordered or dropped closes the connection. The binding is
  at the application layer because TLS may end before overlordd (`tailscale serve`): a certificate for the central's
  name, or a DNS answer, no longer makes anyone the central. No bearer token lives in a config file. Revocation = the
  central deletes the public key; the next connection is refused and the node's sessions are parked.
- **Migration of the handshake**: a node enrolled before centrals had a key pins the key its central presents on its
  first sealed handshake (trust on first use, logged at warn) and is held to it from then on. A node of this release
  never accepts the legacy unsealed offer. The central still accepts a legacy node's unsealed answer, logged at warn,
  so it links and takes the `upgrade` frame; a sealed answer stripped of its key fails as a legacy one.
- **Transport** (decision D2): outbound WebSocket over HTTPS to the central's tailnet name, opened by the node. NAT and
  laptop sleep need no inbound port. The whole handshake runs inside that WebSocket (`GET /node/v1/uplink`), so the
  public front still lets through only it and `POST /node/v1/enroll`. The sealed channel provides confidentiality and
  both ends' identity end to end; per-frame messages carry a sequence number and an id so a replay is refused.
- **What never leaves a node**: the node's `gh` and git credentials, its SSH keys, its keychain, its
  `~/.omp` credentials. A node's model calls go to the server's Mimic hub with a **per-node hub instance key**
  (decision N6): the central mints it on the hub when the node redeems its code (the hub's admin-only
  `POST /control/hub/instances`, with the central's own admin instance key), hands it to the node in the enrollment
  reply alone, and removes it when the node is revoked; no node reaches a provider directly. OAuth refresh tokens
  never reach a node.
- **What the central never holds**: a node's private key, a node's local files outside declared replicas.

## 4. Control channel and protocol

One versioned, typed protocol: `overlord-node/1`. Its schema is a JSON Schema document in `contract/node/v1/`
(alongside the existing `contract/plugin`), generated into Rust types (`crates/overlord-node-proto`) and TypeScript types
(`packages/api`). Every frame:

```json
{ "v": 1, "id": "<ulid>", "seq": 1842, "t": "<type>", "node": "<node id>", "body": { } }
```

Message types (all typed; failures are typed `error` frames with a code from a closed enum):

| Direction | `t` | Purpose |
|---|---|---|
| node to central | `hello` | protocol majors, the Overlord release it runs (`version`), node id, capabilities, host facts (os, arch, cpu, memory, disk free, installed tools) |
| node to central | `load` | heartbeat every 15 s: running sessions, load average, free disk, free memory, queue length; the node's `capabilities` (`vault:1password`, `vault:bitwarden`) and its open vault `grants` (no secret in them); its move to the central's release (`upgrade`: `installing`, `restarting`, `failed` with why) |
| central to node | `upgrade` | the central's release, after each `hello` naming another: the node installs it beside its own in the node role's layout (release tarball checked against `SHA256SUMS`, which must first verify against its `SHA256SUMS.sig`, an Ed25519 signature by the release key the node's binary pins (`crates/overlord/src/upgrade/signature.rs`); an unsigned release is refused; on Debian, the package's root upgrade unit), waits for its sessions' quiet point (bounded as the central's own upgrade), repoints its link and exits for its service manager to start the new binary. Only a newer release is followed: an older one is refused and reported as the move's failure (a node is downgraded locally, by the node role or apt). A node on another release takes no session; a failed move leaves it on its release, is reported in its `load`s and to the main session once, and is tried again on its next connection or the central's next release. Sent only to a node whose `hello` names `caps.self_upgrade` (`crates/overlord/src/node/follow.rs`) |
| central to node | `spawn` | start an omp session in a named replica, with its session file (or a new one), model role, owner ticket |
| central to node | `send` | deliver an IRC notice or a user message to a session, by session name, through the node's mesh |
| central to node | `stop` | stop a session at its quiet point or kill it, with a deadline |
| central to node | `op` | file and process operations on a replica, with its lease epoch: `snapshot`, `restore`, `fetch`, `run` (a command approved by an `approve`) |
| central to node | `ask_approval` | a node's session asks for a machine change through its overlord MCP tool (`node_ask_approval`): session, exact command, script digest, why; the node makes it a request of its own and answers with its `approval` |
| central to node | `exec` | one command the main session runs on the node directly, with no session (`node exec` / `node_exec`): request id, argv, cwd, timeout (≤ 600 s), stdin; run as the node daemon's user, never root, in its own process group, no terminal. Sent only to a node whose `hello` names `caps.exec` |
| node to central | `exec_result` | how an `exec` ended, by request id: exit code or signal, timed out, the first 256 KiB of stdout and of stderr with a truncation flag each, duration, or why it did not run |
| central to node | `exec_mode` | set the node's own `nodes.exec` (`approve`, `unattended`, `off`), asked from the central's settings row `nodes.exec.<node>`: request id, mode. The node takes a mode that lets more run unattended only once its user approved it on the node (the same confirm as an `exec`); a stricter one at once. Sent only to a node whose `hello` names `caps.exec_mode`; the node's `load` names its mode (`exec_mode`) |
| node to central | `exec_mode_result` | the node's `nodes.exec` after an `exec_mode`, by request id, and why it kept its mode when it did (denied, no confirm, unwritable file) |
| central to node | `vault` | a vault grant's call: `grant` of named items for one session (the user approves with Touch ID on the node, which signs in itself), `search` (refs of the grant's items only), `resolve` (refs of its items to values, at most 256 over its life), `revoke`; each names the calling session, and the node answers only the grant's own (docs/specs/2026-12-06-privileged-access.md) |
| node to central | `vault_result` | the answer to a `vault` by request id, or a grant closing by itself; `resolved` is the only frame that carries a credential value. The master password and the vault session never leave the node |
| node to central | `approval` | a machine change a node's session wants to make: request id, session, exact command, script digest, why |
| central to node | `approve` / `deny` | the answer to an `approval`, bound to the exact command's SHA-256 |
| node to central | `event` | session events (state, progress, tool calls, asks, and `transcript` pieces of a tailed session file: file, offset, base64 bytes), in order per session, with `seq` |
| central to node | `tail` | send a session's session file from byte `from` (the length of the central's copy) and then what it grows by, as `transcript` events: the central's copy under `<state>/node-transcripts/<node>/<bucket>/`, which its panel (conversation, watcher state and progress) reads. Asked when the node links, when a status names another file, and on a gap; the node refuses a file outside its sessions root and stays the file's only writer. Sent only to a node whose `hello` names `caps.transcript_tail` |
| central to node | `peers` | every session the node's sessions may message that runs elsewhere (the central's, the other nodes'): name, cwd, status. The node joins its own omp mesh as each of them (`crate::mesh_bridge`). Sent on each connection and when the list changes, only to a node whose `hello` names `caps.mesh_bridge`; the node's own sessions travel in its `load`'s `peers` |
| both | `irc` | one session's IRC message (`write agent://<pid>`) to a session on the other end's side, by session name: `request`, `from`, `from_agent`, `to`, `to_agent`, `body`, `progress`. The receiver delivers it on its own mesh from the sender's proxy; the central carries a node's `irc` on to another node when that node runs its target |
| both | `irc_result` | the receiving mesh's receipt for an `irc`, by `request`: `injected`, `woken`, `revived`, or `failed` with why |
| node to central | `artifact` | a bundle or file the central asked for, by digest |
| node to central | `ask` | a form the node's session raises, delivered as the existing ask |
| both | `session` | a session's transcript for a move (section 7): central `read`, node `manifest` + `piece`s; central `put` + `piece`s; node `done { have, file, digest }`. Paths relative to the holder's own sessions root; a node whose `hello` lacks `caps.session_move` is sent none |
| both | `ack` / `error` | `ack { through }`: every frame of the peer up to that envelope `seq` is taken. `error { code, of }`: a frame refused, with a code from the closed `ErrorCode` |

The schemas are generated from the Rust types into `contract/node/v1/` (`frame.schema.json`, one `<t>.schema.json` per
body, fixtures in `fixtures/`), and from `frame.schema.json` into `packages/api/src/node/frame.gen.ts`; `just
node-schemas` regenerates both, the tests fail on drift, and CI's `scripts/contract-breaking.ts` refuses a breaking
change to v1 unless `contract/node/v2/` is added. `ErrorCode` (closed): `version_unsupported`, `node_unavailable`,
`approval_mismatch`, `stale_epoch`, `unknown_type`, `unauthenticated`, `replay`, `malformed` (not JSON, or an envelope
or body that does not fit its type), `op_failed` (an `op` the node took could not be carried out; added with T8, sent
only in answer to an `op`, which only a central that knows the code sends), `prompt_cancelled` (the user cancelled the
node's password dialog during an approved `run`; sent only in answer to an `op` `run`).

Rules:

- The **existing** session-host wire types (`SpawnSpec`, `SessionStatus`, `ImageContent`, `StreamingBehavior`,
  `AskReply`, `Ask`) are carried **unchanged** inside `spawn`, `send`, `event` and `ask` bodies. They live in
  `overlord_node_proto::session`, which overlordd's session host uses too. The protocol does not define a second session
  model.
- The existing mesh notice (`mesh.rs`, `Irc::tell`) is carried by `send`. The node's overlordd delivers it on its
  local daemon exactly as the central does today.
- Each host's omp mesh is a Unix socket of its own, so sessions on two hosts never meet on one. Each overlordd
  bridges them (`crates/overlord/src/mesh_bridge.rs`, `crates/overlord/src/node/mesh_relay.rs`): it joins its own mesh
  as one proxy peer per session running elsewhere, titled with that session's name, on a pid at or above
  4 200 000 000 (no host hands out such a pid, and the daemon keys peers by pid). `agent://peers?all` lists the
  proxies beside the host's own sessions; a `write agent://<proxy pid>` becomes an `irc`, and its `irc_result` the
  sender's receipt, so the sender's session file records a delivered send to the receiver's name and the receiver
  reads it from the sender's name, as between two sessions of one host.
- `load` replaces a "who is alive" poll; the central never polls a node.
- Ordering: the envelope `seq` counts the sender's frames, strictly increasing per node and direction and kept across
  reconnects; `ack { through }` names the highest contiguous one taken and a reconnect replays the outbox after it; a
  frame already taken is dropped, an `id` taken with another `seq` is refused with `replay`. Events also carry a
  per-session `seq`; duplicates are dropped by `(node, session, seq)`.
- Versioning: `v` is the major. The `hello` carries the supported majors; a node whose major the central does not
  support is refused with `version_unsupported` and its sessions park. Additive fields are minor and ignored when
  unknown.
- No free text is parsed anywhere. Log lines are data in `event` bodies, never a field the central reads by pattern.
- `exec` is not a machine change: it runs nothing as root and sets up no password prompt, so a `sudo` asking for a
  password gets no answer. What needs a privilege still goes through an approval (section 9.1). Each `node exec` leaves
  a `web_audit` row `node.exec` on the central (node, argv, cwd, timeout, exit code, duration), never the output.
- The node decides each `exec` itself (`crates/overlord/src/node/node_exec.rs`), before anything spawns:
  `nodes.exec` in the node's own `overlordd.json` set to `off` refuses every one; `unattended` runs every one with no
  confirm, and so does an approved machine change (section 9.1); `approve`, the default, goes on. The central changes
  it only by asking the node (`exec_mode`): the node takes a looser mode only once its user approved it there, a stricter
  one at once, and records each change in its audit log. Vault grants keep their own Touch ID approval whatever the
  mode. Under `approve`, a
  read-only allowlist runs unattended (argv form only, a bare program among `uname`, `sw_vers`, `hostname`, `whoami`,
  `id`, `uptime`, `date`, `df`, `pwd`, with only their listed flags, no stdin, taken from the system's bin directories);
  anything else runs only once the user approves it on the node, in `overlord-vault-helper confirm` (the full argv,
  directory and stdin, then Touch ID or the Mac password). A node with no helper runs the allowlist alone. The node
  keeps its own audit log, `<state>/node-exec-audit.jsonl` (0600): a `started` line it cannot write runs nothing. The
  command's environment lacks `SUDO_ASKPASS` and the password managers' session tokens (`OP_SESSION_*`, `BW_SESSION`).
- A session's `node exec` goes through the guard a session's own shell commands do (`crates/overlord/src/guard/node_exec.rs`),
  on the central before the `exec` is sent: its argv as a quoted command line, its stdin as a heredoc, the session's
  standing and the workspace's `guard.push` ladder from the db. A refused command is never sent; its result is
  `not_run` with the guard's text. What the central cannot read of the node (its checkout's branch, git aliases, links)
  refuses a command that depends on it.

## 5. Where work runs (placement)

A **placement** is decided by the central, for each `spawn`, by a pure function in `overlord-core` (no IO, unit
tested). Inputs: the request (explicit target, kind, expected duration), each node's last `hello` and `load`, and the
replicas it holds.

Order of rules, first match wins:

1. **Explicit target.** The user names a node ("on my laptop"): that node, or the spawn is refused with
   `node_unavailable` and the user is told which node is offline. Never silently moved.
2. **Replica locality.** A task on a repository whose replica is current on exactly one node runs there, unless it is
   long (rule 3).
3. **Long-running.** A task whose estimate is over 1 h, or marked `durable`, goes to the central server. The server is
   always on and not a laptop.
4. **Capabilities.** A task that needs a tool (`brew`, a GUI, a macOS-only binary) goes to a node that reports it.
5. **Load.** Among eligible nodes, the lowest queue length, then the most free memory. Ties go to the central.

Who decides: the central, always. The user overrides with an explicit target. A session never picks its own node.

Policy file: `settings` (central) `nodes.placement` with the defaults above; editable in the panel, typed.

## 6. Repositories, worktrees and folders

**Central home** is the canonical layout, `~/.overlord/home/` on the server (decision D5): `repos/<owner>/<name>` (clones),
`worktrees/<slug>` (ticket worktrees, as today under `~/.herdr/worktrees`), `folders/<name>` (plain folders, no git).
Git is the only truth for committed state.

**Replicas.** A node holds a replica of a repository or folder under its own home, same relative path. Two kinds of
state move:

| State | How it moves | When |
|---|---|---|
| committed | `git fetch` from the central's bare remote over the tailnet | on spawn, and on each `load` if behind |
| uncommitted and untracked work | `git bundle` of the branch plus a tar of every untracked file that is not generated, ignored or not, with a manifest of digests | at a quiet point (a session's `stop` or a checkpoint the central asks for) |
| folder (no git) | `snapshot` of the folder: a manifest of paths, sizes and digests; only changed files travel | at a quiet point |
| generated content | never | rebuilt on the target |

A replica is a **perfect copy** (decision N3): secrets in the tree (`.env*`, `*.pem`, `*.key`) travel with it. Only
**generated content** stays behind. A path is generated when both hold: git ignores it (`git check-ignore`; in a folder
without git this test is skipped), and it matches an entry of the typed list `nodes.replica.generated` (settings, each
entry `{ glob, kind: build_output | dependencies | cache }`). Default list: `target/`, `dist/`, `build/`, `.next/`,
`out/` (build output); `node_modules/`, `.venv/`, `vendor/bundle/` (dependencies); `.cache/`, `.turbo/`,
`__pycache__/`, `.pytest_cache/`, `coverage/`, `.gradle/` (cache). An ignored path off the list travels; a listed path
git tracks travels.

Invariants:

- **Single writer per worktree.** A replica is writable on exactly one machine at a time. The central holds the
  **lease** (`replica_lease` row: replica, holder node, epoch). A move = quiet-point snapshot on the old holder, transfer,
  restore on the new holder, lease epoch +1. A holder whose epoch is stale is refused on every `op` and its sessions
  are stopped.
- **No size limit** (decision N4): a replica moves whatever its size; the manifest's digests make a repeated move send
  only what changed.
- **Conflicts** cannot arise from a single-writer lease. A replica that diverged (a node wrote while parked) is
  restored as a new branch `node/<node>/<slug>` and the central opens a `QUESTION` to FizzyMeitner instead of merging.
- A "folder, not a repo" is a replica without git: the lease and snapshot rules still apply; there is no merge.

## 7. Session and process movement

- **Session files move; transcripts follow.** `overlord node move <session> --to <node|central>`
  (`crates/overlord/src/node/move.rs`) copies the omp session file and everything under the directory beside it (its
  subagent transcripts, spills, blobs) over `session` frames, relative to each holder's own sessions root, and checks
  the copy by the tree's digest on the new holder. The new holder resumes the file with `--resume`
  (`SpawnSpec.restore`); the recorded cwd is re-rooted by omp's existing missing-directory move, so no omp change is
  needed. `omp session pack|unpack` is not used: `unpack` answers the file it wrote as text on stdout, which a typed
  channel cannot carry. The replica's files are not part of the move: the session runs on the replica the new holder
  has (made empty when it has none).
- **Live sessions stop at a quiet point, then resume.** A session never moves while streaming: the move waits for its
  turn to end (at most 900 s, never aborting it), stops it, copies the transcript, hands the replica's lease over, and
  starts it on the new holder. Everything that can be refused is refused before the stop; a copy or a start that fails
  gives the lease back and starts the session again where it was, on its own transcript. A parked session does not
  move: the transcript is read off its holder.
- **Processes**: services (`run_process` with `service: true`) do not move. Each declares
  `on_move: restart | stop | none` (`run_process`'s `on_move`, kept on its queue record). The default is `restart`:
  the service is ended and the moved session is told to start it again on the new holder; `stop` ends it, `none` leaves
  it running. A node's own services are the node's: a move off a node ends none of them. omp's daemon units have no
  move policy or move event; that is proposed to omp. A process the user started by hand is never moved.

## 8. Sessions on a node, as any other agent

- The board, chat and merge slots show a node session with a **node badge** (`laptop`, `server`) and its status. It is
  the same row, the same pane, the same `SessionPane`; `home_id` and `cwd` name the node replica.
- **Merge slots stay on the central.** A session on a node orders its slot, attaches its PR, marks `ready` and is
  called through the central exactly as today (the merge procedure in AGENTS.md is unchanged). The node's `gh` account
  is not used to merge.
- **Session layer.** A node session starts with its session layer, carried in the `spawn` frame's `SpawnSpec.env`:
  `OVERLORD_SESSION`, `OVERLORD_PROFILE`, `OVERLORD_KEY`, `OVERLORD_MAIN` and a session token the central minted for
  that start (`ovl_a_…`, proving that one session while it is a member of its workspace, retired by its next start;
  never the central's API token). The node binds `OVERLORD_URL` to the central's URL as the node reaches it. So the
  Overlord extensions load, the merge guard (`overlord guard check` on the node) reads the central's merge facts with
  the session's token, and the `overlord` MCP entry reaches the central's `/api/mcp`. A spawn without the layer is
  refused: by the central before the frame leaves, and by the node as `malformed` before it takes the frame. A node
  whose `hello` lacks `caps.session_layer` (one older than the layer, which would not bind `OVERLORD_URL`) is sent no
  session. The session's row records its node (`sessions.node`): the central's restore never starts it on the
  central, `node stop` retires it (its token with it), and a start that surely never reached the node retires it at
  once. Its name follows the session-name rule (unique across workspaces without case, never reused elsewhere).
- **The guard runs on the node** (`crates/overlord/src/guard/`): the node's overlordd holds the same guard rules,
  pushed as typed `policy` data in `spawn`, so a session on a node cannot do what a session on the central cannot.
  The central's access overlays (`session_access.rs`) are sent as typed data, not rebuilt on the node.
- **A machine change is asked from the session's own MCP tool.** The session calls `node_ask_approval` (its overlord MCP
  entry, on the central); the central checks the session is placed on the node and sends it an `ask_approval`, which the
  node makes a request of its own (`NodeApprovals::request`: the node's own request id, the session's directory), so the
  command a card shows is the one the node holds. `/api/mcp` lists `node_ask_approval` to a session placed on a node
  alone, and the central refuses the ask itself for a node whose `hello` lacks `caps.ask_approval` (one older than it,
  which would refuse the frame's `t`) naming the update to make. What the node refuses reaches the session as a notice,
  and so do the user's answer and the run's result; the card, the approval and the run are the same as any other
  machine change (section 9.1).
- **Models**: every model call goes to Mimic (the central's hub, or a per-node key), never to a provider from the node.
- **Logs and artifacts** come back as `event` and `artifact` frames; the central stores them by digest. A node keeps its
  own copy until the central acknowledges it, then may delete it.

## 9. The two examples, step by step

### 9.1 "Overlord, please install Homebrew on my laptop"

1. The user writes in chat (central). Overlord decides this is a machine change on node `laptop`: explicit target.
2. The central spawns a sub-agent on `laptop` with the task and the policy. The node's session plans the install and
   proposes the exact command: `/bin/bash -c "$(curl -fsSL …)"`, its SHA-256 of the script, and that it needs `sudo`.
3. The session asks with its own MCP tool, `node_ask_approval` (its overlord MCP entry, which reaches the central); the
   central sends its node an `ask_approval` and the node makes it a request of its own. The node then sends an
   `approval` request to the central (typed: node, command, script digest, why). The central shows it in the panel, in
   the user's chat, as an approval card. Nothing runs before the user approves.
4. The user approves the exact command. The central sends `approve` with the command hash. The node runs the command
   only if its hash matches; otherwise it refuses with `approval_mismatch`. Before it runs, the node asks the user
   again on its own screen (`overlord-vault-helper confirm`: the whole command, at most 16 KiB, its directory, the
   session's why quoted as its claim, then Touch ID or the Mac password): the central's `approve` alone runs nothing.
   Denied, cancelled or unanswered, nothing runs and the central hears `prompt_cancelled`; a node with no helper runs
   no machine change (`op_failed`).
5. The `sudo` password is not sent. The prompt appears on the laptop itself, in macOS's own dialog (`sudo`'s askpass,
   `SUDO_ASKPASS`, through `osascript`, written per run in a 0700 directory and removed after it); the user types it
   there. This is the only place a secret is typed; the central never sees it. A cancelled dialog comes back to the
   central as `prompt_cancelled` and the card says so.
6. Output streams back as `event` frames; the session reports done with the `brew --version` line it observed. The
   board shows the node session as done; its ticket gets the note.

### 9.2 "Overlord, run this huge refactoring"

1. The central receives the task. It is long (flagged `durable` by the planner, or estimated over 1 h): placement rule 3
   picks `server`.
2. The central creates the worktree `~/.overlord/home/worktrees/<slug>` on the server (as today) and spawns the session
   there, on the central's own omp daemon. No node is involved.
3. The session runs, merges through slots as usual, and survives a laptop sleeping: it is on the server.
4. If the user adds a node later and asks to move the work there, the flow is the replica move of section 6 and 7.

## 10. Security and failure modes

| Risk | Control |
|---|---|
| Stolen node key | Revoke by deleting its public key; sessions park; its Mimic hub instance key is revoked with it. Node keys are per-node, never shared |
| Central compromised | Out of scope for nodes; limit the blast radius by keeping node secrets local (section 3) |
| A node runs an unapproved machine change | Approval bound to the exact command hash; the node refuses any other command, and runs the approved one only once its user approved it again on the node |
| A central taken over runs commands on a node (`node exec`) | The node runs only its read-only allowlist unattended; anything else needs its user's confirm on the node; `nodes.exec=off` in the node's own file refuses all; the node keeps its own audit log. A node its user set to `unattended` (approved on the node) runs whatever the central sends: that is the user's trade, undone from the central's settings with no dialog or in the node's own file |
| Someone with a certificate for the central's name, or its DNS, poses as the central | The node links only with a central that signs the handshake with the key it pinned at `node join`; every message after it is sealed to the two ends |
| Replay of a frame | `id` and `seq` per node; duplicates dropped; a sealed message replayed or reordered on the wire closes the connection |
| Two machines write one worktree | Single-writer lease with epoch; stale epoch refused |
| A prompt in a node's target content asks the central to do something | Content is data: no free-text parsing, approvals gate every machine change |
| Node offline mid-task | The session is parked at its last `event` seq; the ticket waits (`subject_wait` on `node:<name>`); no automatic move of a live session. The user chooses: wait, move to the server (replica move), or fail. Default: wait |
| Central unreachable | Nodes keep their sessions running (their omp is local). Events go to a local outbox (`nodes.outbox.max_bytes`, 256 MiB); on reconnect the node replays from the central's last ack. Merge slots and board update wait for the central; a node session can only write to its replica, never merge |
| Clock skew | Ordering uses `seq`, not time. Times are display only |
| Disk full on a node | `load` reports free disk; placement skips a node under 5 GiB free |

## 11. Migration

- No node enrolled means the node registry is empty and the placement function returns the central for every spawn:
  today's behaviour, byte for byte in the session host path.
- The protocol ships as `caps.nodes = 1` in `hello`; overlordd without the feature never opens an uplink.
- The database gets three tables (`nodes`, `node_keys`, `replica_leases`) in a forward migration; no existing table
  changes.
- Snapshot and bundle formats are versioned in their manifest, so a later format needs no flag day.

## 12. Smallest first slice

Proves the whole loop with one node and one remote session, one command. Scope:

1. `overlord node enroll` and `overlord node run` for one node (the laptop), enrollment and the Ed25519 challenge.
2. The `hello` and `load` frames, shown in the panel as a node row.
3. `spawn` of one omp session on the node in one replica folder (no git movement yet), `send` of one message, `event`
   stream back to the board, `stop`.
4. Acceptance: the node session appears as a row with the node badge, answers a message sent from the central, and its
   events arrive in order after a dropped connection (replayed from the last ack).

Not in the slice: approvals, replica leases, snapshots, moving sessions, placement beyond an explicit target, the
Homebrew flow (its approval is the first follow-up).

## 13. Testing

Unit tests only, as AGENTS.md requires: the protocol round-trips and rejects unknown majors; placement is a pure table
test; the lease and epoch rules are pure; the outbox replay is driven by an in-process fake node (`overlord-testkit`
pattern). No real network, no spawned omp in tests: `Exec` and `Processes` are scripted, as the existing `fake.rs`
backends do.

## 14. Questions for the owner

Answered by the owner on 2026-12-11: [decisions.md](decisions.md), "Decided by the owner".
