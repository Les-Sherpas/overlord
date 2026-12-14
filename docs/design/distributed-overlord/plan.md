# Implementation plan: distributed Overlord

Each ticket is independent once its dependencies land. Foundations first. The owner approved [README.md](README.md) on
2026-12-11. Every ticket is unit-tested (AGENTS.md "Tests"): no network, no spawned omp or git in tests;
`Exec`, `Processes` and an in-process fake node are injected.

Dependency legend: `after T1` means the ticket needs T1's types or tables.

## T1. Protocol contract `overlord-node/1`

- Files: `contract/node/v1/*.schema.json` (one schema per frame type and a `frame.schema.json` envelope);
  `crates/overlord-node-proto/` (new crate, types only, generated or hand-written to match, plus round-trip tests);
  `packages/api/src/node/` (generated TypeScript types, no logic).
- Interfaces: `Frame { v, id, seq, t, node, body }`; `enum Body` with one variant per `t` in README section 4; closed
  `ErrorCode` enum (`version_unsupported`, `node_unavailable`, `approval_mismatch`, `stale_epoch`, `unknown_type`,
  `unauthenticated`, `replay`, `malformed`; no `replica_too_large`, N4). Done in `overlord_node_proto` (D18).
- Acceptance: a frame with an unknown `t` fails with `unknown_type`; an unknown major fails with
  `version_unsupported`; additive unknown fields are ignored; `contract/` schemas validate the fixtures.

## T2. Node registry and enrollment (central)

- Files: `crates/overlord-db/` migration (forward only: `nodes`, `node_keys`, `replica_leases`); new module
  `crates/overlord/src/node/enroll.rs`; CLI `overlord node enroll <name>` in `crates/overlord/src/cli/`.
- Interfaces: `enroll::issue(name, now) -> EnrollCode { code, expires }`; `enroll::redeem(code, public_key, now) ->
  NodeId` (single use, 15 min); `registry::verify(node_id, challenge, signature) -> bool`.
- Depends on: T1 (types).
- Acceptance: a code redeems once; a second redeem is refused; an expired code is refused; a bad signature on the
  challenge is refused; deleting a key makes the next verify fail.

## T3. Node mode of overlordd

- Files: `crates/overlord/src/node/uplink.rs` (WSS client, reconnect with capped backoff, outbox),
  `crates/overlord/src/node/mod.rs`; a `--node <central-url>` flag on the existing daemon entry in `daemon/boot.rs`.
- Interfaces: `Uplink::connect(config, identity) -> Uplink`; `Uplink::send(Frame)`; `Outbox::push / ack_through / replay`.
- Depends on: T1, T2.
- Acceptance: challenge answered with the node's key; `hello` then `load` every 15 s; after a dropped connection the
  outbox replays from the last ack with no duplicate `seq` delivered; the outbox refuses past 256 MiB with `outbox_full`.
  Unit test uses an in-process fake central, not a socket.

## T4. Remote backend behind the existing seam

- Files: `crates/overlord/src/rpc/remote.rs` (`RemoteBackend` implementing `rpc::backend::Backend`, the same trait
  `RpcHost` uses); `crates/overlord/src/session_host.rs` gains the node badge field on `SessionPane`.
- Interfaces: a session spawned on a node is addressed by name exactly like a local one; `RemoteBackend` turns each
  `Backend` call into a `spawn` / `send` / `stop` frame and reads state from `event` frames.
- Depends on: T1, T3.
- Acceptance: the existing `Backend` contract tests (the `fake.rs` scenarios) pass against `RemoteBackend` driven by
  an in-process fake node; a session's status comes from `event` frames in `seq` order.

## T5. Spawn, send, stream, stop on a node (the first slice)

- Files: `crates/overlord/src/node/session.rs` (node side: runs its local session host child for a `spawn`, relays
  `send` through its local mesh (`mesh.rs`), forwards `event` frames); `crates/overlord/src/node/mod.rs` wiring.
- Interfaces: node side handles `spawn`, `send`, `stop`; the omp child is the existing `RpcHost` child on the node
  (no new session engine).
- Depends on: T3, T4.
- Acceptance: a fake node with a scripted `Processes` accepts `spawn`, forwards a `send`, emits `event`s in order,
  and stops on `stop` at the quiet point. This is the first slice's acceptance from README section 12.

## T6. Placement

- Files: `crates/overlord-core/src/placement.rs` (pure function, no IO); settings key `nodes.placement` in the existing
  settings store; the spawn path in `crates/overlord/src/swarm/` calls it.
- Interfaces: `place(request: &SpawnRequest, nodes: &[NodeState], replicas: &[ReplicaState]) -> Placement |
  Refusal` where `Placement::{Node(NodeId), Central}`; `Refusal::NodeUnavailable(name)`.
- Depends on: T1 (types), T2.
- Acceptance: a table test covering each rule in README section 5 in order: explicit target first; an offline explicit
  target is refused and never moved; a long task goes to the central; a missing capability picks a capable node;
  ties go to the central.

## T7. Approvals for machine changes

- Files: `crates/overlord/src/node/approval.rs`; the approval card in the web app's chat (`web/src`, a view only; the
  logic in `packages/core/src/node/approval.ts`).
- Interfaces: `Approval { node, command, script_sha256, why }`; the node runs a command only when its hash matches the
  approved one (`approval_mismatch` otherwise).
- Depends on: T1, T5.
- Acceptance: an approved command runs; a changed command with the same request id is refused; a denied request
  never runs; the central never receives a password (a test asserts no frame carries a `password` field).
- Follow-up, landed once node sessions had the overlord MCP (T4/T5): a node's session asks with its own tool
  (`node ask-approval` / `node_ask_approval`, the `ask_approval` frame, `caps.ask_approval`), which the central serves
  and its node makes a request of its own (README section 8).

## T7b. Direct commands on a node

- Files: `crates/overlord/src/node/node_exec.rs` (central: the runs waiting for their `exec_result`; node: the run
  itself), the `exec` and `exec_result` frames and `caps.exec` in `overlord_node_proto`, the verb `overlord node exec`
  (`node_exec`, main session only) in `crates/overlord/src/cli/node.rs`.
- Interfaces: `Links::exec(node, ExecBody) -> ExecResultBody`; `NodeExecs::answer(&ExecBody) -> ExecResultBody`.
- Acceptance: a command's exit code, stdout, stderr and stdin round-trip through an in-process fake node; a timeout
  stops the whole process group; each stream keeps its first 256 KiB and flags the rest; a non-main session is refused
  before anything reaches the node; each call leaves a `web_audit` row without the output.

## T8. Replicas, leases and snapshots

- Files: `crates/overlord/src/node/replica.rs` (manifest with digests; the generated-content rule of README section 6
  and its typed list `nodes.replica.generated`, N3), `crates/overlord/src/node/lease.rs` (epoch rules, pure).
- Interfaces: `Manifest { files: [{path, size, sha256}], bundle: Option<Sha256> }`;
  `lease::acquire(replica, node) -> Epoch`; `lease::check(replica, node, epoch) -> Ok | stale_epoch`.
- Depends on: T2, T5.
- Acceptance: a stale epoch is refused on every `op`; a second acquire without release is refused; `.env*`, `*.pem`
  and `*.key` files appear in a manifest, ignored or not; a git-ignored path on the generated list never does; a listed
  path git tracks does; there is no size limit (N4); a diverged replica restores as `node/<node>/<slug>`.

## T9. Session move

- Files: `crates/overlord/src/node/move.rs` (quiet-point snapshot of session file and subagent transcripts, restore,
  `open_session` on the new holder, lease hand-over).
- Depends on: T5, T8.
- Acceptance: a move of a session between turns leaves the transcript and subagent transcripts identical by digest;
  a move requested mid-turn waits for the quiet point; a session whose unit has `on_move: stop` is stopped, not
  restarted.

## T10. Offline and reconcile

- Files: `crates/overlord/src/node/offline.rs`; the ticket wait on `node:<name>` in `crates/overlord/src/vigie/`-style
  wait facts (reuse the existing `subject_wait` mechanism; no new wait kind).
- Acceptance: a node going silent parks its sessions and sets the ticket to wait; the user's choice (wait, move,
  fail) is typed; reconnect resumes from the last `seq`; a node that was revoked is parked and never resumes.

## T11. Board and chat surfaces

- Files: `packages/core/src/node/` (a view model: node badge, status, last `load`); `web/src/features/` (a badge on
  the session row, a node status line in the panel). The node list is not a new page (D15).
- Acceptance: a node session shows its badge; a parked node session shows `node asleep`; no yellow or red text
  (Settings rule in AGENTS.md); the side-panel guard test passes.

## T12. Model calls through Mimic

- Files: `crates/overlord/src/mimic/` (per-node hub instance keys, N6: `proxyd hub instance add <node>` on the server
  at enrollment, removed at revocation); the node's omp is started with the server's Mimic hub URL and its key.
- Acceptance: a node session's model config names the server's Mimic hub, never a provider URL; a node key is refused
  after revocation.

## T13. Migration and regression guard

- Files: a test in `crates/overlord/src/tests/` proving that with no node enrolled, `place` returns `Central` for
  every request and the session host path is unchanged.
- Depends on: T6.
- Acceptance: the existing session host tests pass untouched.

## Order

1. T1, T2 (foundations; in parallel with T6 which needs only types).
2. T3, T4, T5 (the first slice; one implementation ticket with these three is acceptable if it stays small).
3. T6, T7, T13.
4. T8, T9, T10.
5. T11, T12 (surfaces and model routing).

Each ticket is one PR and one merge slot, per the merge procedure.
