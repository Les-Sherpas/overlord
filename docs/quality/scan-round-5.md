# Code quality scan — round 5

**Config**: target=`crates/*/src`, `web/src` on main 353f7cf (rounds 1-4 merged: #151, #152, #158, #159, #170, #171, #186, #189; the round-3 and round-4 behaviour tickets #166, #169, #184, #187, #188 merged) · depth=thorough · focus=all · stack=react (react-core, react-architecture, react-tooling, web-platform lenses) · 40 reviewers (6 categories × 6 slices, 4 React lenses), 42 checker batches, off-limits = the 85 source files of the 6 open pull requests (#124, #175, #193, #194, #196, #197).

**Summary**: 115 findings confirmed (0 critical / 0 high / 3 medium / 112 low), 10 refuted in verification, out of 125 reported. **No Critical and no High finding: the loop stops here and this report is its deliverable.**

**Why no High**: no reviewer rated a finding High, and no checker raised one. The only findings that read as defects, not as maintenance cost, are listed under "Needs a human" with the failing path each checker could trace; none is a crash, a data loss or a security breach on a production path.

**Fixed in this round**: none. The stop condition is "a verified round without High", so the round-5 findings are left open and the report is merged on its own. Every finding below has status `open`; the 98 marked fixable can be taken in any later clean-up.

**Round 4 held up**: the round-4 fixes were re-read by the reviewers. The two leftovers they found are named here: `BoxFuture` still reachable through `rpc::backend` (`r5-arch-orch-1`, `r5-arch-daemon-3`) and `crate::locks::lock` still written inline in several files (`r5-design-orch-1`, `r5-design-rustlib-2`, `r5-state-orch-1`). Round 4 introduced one layering edge: `web/src/lib/visitState.ts` imports `features/chat/drafts` (`r5-arch-web-1`).

**Coverage**: each reviewer had a request budget of about 24 requests, so slices were covered by targeted reads of their largest files plus pattern searches, not a line-by-line read. Several reviewers named what they did not read; those areas are not cleared. The four React lens reviewers (react-core, react-architecture, react-tooling, web-platform) found nothing new; the web findings below come from the category reviewers.

## Ranked findings

| rank | priority | severity | category | location | pattern | status |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 50 | medium | State management | crates/overlord/src/footprint/ranked_for.rs: FootprintDoor::root (lines ~66-75), roots field | Cache that memoises transient failures and holds a lock across a blocking call (`r5-state-daemon-1`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 2 | 45 | medium | Appropriate complexity | web/src/features/chat/Transcript.tsx: Transcript (lines 284-540) | Long component mixing scroll anchoring, send-follow, minimap fill and floating-bar state with rende… (`r5-complex-web-1`) | open |
| 3 | 35 | medium | Appropriate complexity | web/src/features/sessions/TicketHistory.tsx: TicketHistory (lines 550-718) | Long component: scroll preservation, pill counting, keyboard handling and layout in one body (`r5-complex-web-3`) | open |
| 4 | 55 | low | Design principle adherence | crates/overlord/src/merge/attach.rs fn lock (L32-34); merge/facts.rs L425, L441, L473; merge/mass_deletion.rs… | Duplicated logic (DRY): poison-tolerant mutex lock re-written inline beside crate::locks::lock (`r5-design-orch-1`) | open |
| 5 | 50 | low | Design principle adherence | crates/overlord/src/upgrade/release.rs:494-505 (latest.json write); crates/overlord/src/upgrade/run.rs:822-83… | Duplicated logic (DRY) with drift: hand-rolled fixed-sibling temp-file-and-rename writes instead of… (`r5-design-node-3`) | open |
| 6 | 45 | low | Architecture coherence | crates/overlord/src/ci_main/pass.rs:160-180 (open_ticket) | Duplicated store query in a feature module (`r5-arch-daemon-2`) | open |
| 7 | 45 | low | Code clarity | crates/overlord-node-proto/src/vault.rs:150-151 (VaultCall::Grant.reason) | Magic number duplicating a named limit (`r5-clarity-rustlib-1`) | open |
| 8 | 40 | low | Code clarity | crates/overlord/src/swarm/waits.rs:130,145-146,153,159,232,339,627,642,660,714 (parse_fact, Fact.kind); swarm… | Magic strings: wait-fact kinds as bare literals (`r5-clarity-orch-1`) | open |
| 9 | 40 | low | Code clarity | web/src/features/shell/RestartDialog.tsx:47 (lost-phase description) | Magic number duplicated from a named constant (`r5-clarity-web-1`) | open |
| 10 | 40 | low | Appropriate complexity | web/src/features/table/useDataTable.tsx: useDataTable (lines 151-276) | Single hook builds toolbar and body JSX with repeated compound conditions (`r5-complex-web-4`) | open |
| 11 | 40 | low | Dead code and unused artifacts | crates/overlord/src/cli/notify.rs (whole file, 40 lines: notify_verb, notify_sync_verb, register) | Orphan file (tracked, never compiled) (`r5-dead-api-2`) | open |
| 12 | 40 | low | State management | crates/overlord/src/merge/attach.rs fn lock (l.32); merge/facts.rs l.425,441,473; merge/mass_deletion.rs l.28… | Shared mutable state accessed through bypassed canonical helper (poison-tolerant lock spelled five … (`r5-state-orch-1`) | open |
| 13 | 35 | low | Architecture coherence | crates/overlord/src/upgrade/run.rs:1-1324 (non-test part) | God module (still present; round-1 design-daemon-4 was deferred while upgrade/** was held, the file… (`r5-arch-node-1`) | open |
| 14 | 35 | low | Code clarity | crates/overlord/src/api/transcript.rs:297, 342, 366, 384 (drawn, transcript_before, transcript, internal para… | Misleading boolean name: `internal` means "show every harness notice" (`r5-clarity-api-3`) | open |
| 15 | 35 | low | Appropriate complexity | crates/overlord/src/cli/node.rs: spawn_verb (lines ~257-335) | Failure state encoded in a positional tuple through nested matches (`r5-complex-api-4`) | open |
| 16 | 35 | low | Appropriate complexity | crates/overlord/src/ci_main/pass.rs ci_main (l.466-556) | Long function mixing abstraction levels (`r5-complex-daemon-1`) | open |
| 17 | 35 | low | Appropriate complexity | crates/overlord/src/supervisor/stagnation.rs check_held_reviews (l.959-~1035) | Long function mixing selection and message composition (`r5-complex-daemon-2`) | open |
| 18 | 35 | low | Appropriate complexity | crates/overlord/src/browser/mux.rs: Mux::response (lines 552-657) | Long dispatch function with nested handling inlined in match arms (`r5-complex-node-2`) | open |
| 19 | 35 | low | Design principle adherence | crates/overlord/src/api/routes/github.rs repo_of (l.45-50); api/routes/mcp_auth.rs server_of (l.153-158); api… | Duplicated logic (DRY): audit-row target 'the body's text field X' hand-written in four route modul… (`r5-design-api-1`) | open |
| 20 | 35 | low | Design principle adherence | crates/overlord/src/vault/scan.rs:128-152 git | Duplicated logic (DRY): vault/scan.rs re-implements RealExec's 'git runs as the code user' isolatio… (`r5-design-node-2`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 21 | 35 | low | Design principle adherence | crates/overlord/src/swarm/dispatch.rs L95-110 (SELECT 1 FROM subjects); crates/overlord/src/swarm/start.rs se… | Duplicated logic (DRY): ticket (subjects) queries still written as raw SQL in swarm/merge beside th… (`r5-design-orch-2`) | open |
| 22 | 35 | low | Design principle adherence | crates/overlord-core/src/exec.rs :: enum CallEnv (l.88-92), Call::env (l.105), Call::new (l.127), Call::env_a… | Speculative generality (YAGNI): one-variant enum CallEnv wrapping a plain map (`r5-design-rustlib-1`) | open |
| 23 | 35 | low | Design principle adherence | web/src/features/chat/Message.tsx said (l.53-63, `when.toLocaleString(LOCALE)` l.60) and l.101 (`new Date(at)… | Duplicated logic (DRY): full date-time formatting bypasses the shared formatter (`r5-design-web-1`) | open |
| 24 | 35 | low | State management | crates/overlord/src/rpc/supervisor/mod.rs: Entry.pid (l.270) beside Entry.child: Option<ChildRef> whose Child… | Duplicated mutable source of truth: Entry.pid shadows ChildRef.pid (`r5-state-api-1`) | open |
| 25 | 30 | low | Architecture coherence | crates/overlord/src/isolation/mod.rs: hosting_parts (l.101-119); counterpart rpc/supervisor/mod.rs:154 (crate… | Circular dependency: isolation composes rpc::supervisor's process backends while rpc::supervisor de… (`r5-arch-api-1`) | open |
| 26 | 30 | low | Architecture coherence | crates/overlord/src/rpc/backend.rs:21 (pub use crate::future::BoxFuture); crates/overlord/src/rpc/mod.rs:6 (p… | Compatibility re-export shim left by a move: three import paths for one type (remaining part of r4-… (`r5-arch-orch-1`) | open |
| 27 | 30 | low | Code clarity | crates/overlord/src/api/session_auth.rs:19-36 (struct WebGuards, impl Default); uses at crates/overlord/src/a… | Misleading name and magic numbers: rate-limit buckets named by key type, with unnamed rates (`r5-clarity-api-2`) | open |
| 28 | 30 | low | Code clarity | crates/overlord/src/api/gate.rs:233-245 (BodyCap::plugin_storage) | Magic number and duplicated literal in a user-facing limit message (`r5-clarity-api-4`) | open |
| 29 | 30 | low | Code clarity | crates/overlord/src/mcp.rs:13 (mcp_config_path); crates/overlord/src/mcp_auth/config.rs:59 (mcp_config_file);… | Inconsistent terminology / duplicated concept: two named helpers plus inline joins for the one mcp.… (`r5-clarity-daemon-1`) | open |
| 30 | 30 | low | Code clarity | crates/overlord/src/lavish/runtime.rs:285 (pinned_version); crates/overlord/src/lavish/tools.rs:75; crates/ov… | Magic strings: the lavish-axi package name repeated as a literal beside its named constant (`r5-clarity-daemon-2`) | open |
| 31 | 30 | low | Code clarity | crates/overlord/src/github_app/mod.rs: App::call (line 335), callers lines 249, 287, 319 | Magic boolean selects HTTP verb (`r5-clarity-node-1`) | open |
| 32 | 30 | low | Code clarity | crates/overlord/src/upgrade/run.rs: restart_core (1110) -> core_job::reload (core_job.rs:91-100) | Magic boolean direction flag (`r5-clarity-node-2`) | open |
| 33 | 30 | low | Code clarity | crates/overlord/src/merge/train/lifecycle.rs:20 ensure_train_of_slot vs :73 ensure_train_for_slot | Near-identical names for different operations (`r5-clarity-orch-3`) | open |
| 34 | 30 | low | Code clarity | crates/overlord-core/src/ticket_history.rs:282 (merge_event_entry) and :308 (slot_event_entry), slot_text mat… | Repeated magic strings for event kinds (`r5-clarity-rustlib-2`) | open |
| 35 | 30 | low | Appropriate complexity | crates/overlord/src/api/gate.rs: gate (lines ~54-135) | Central middleware with one large match whose Child and Session arms carry full audit/cookie logic (`r5-complex-api-6`) | open |
| 36 | 30 | low | Appropriate complexity | crates/overlord/src/processes/runner.rs run_command (l.291-368) | Long function with four-arm select loop (`r5-complex-daemon-3`) | open |
| 37 | 30 | low | Appropriate complexity | crates/overlord/src/processes/pass.rs view_of (l.523-603) | Long function assembling a view with counter-mutating closure (`r5-complex-daemon-4`) | open |
| 38 | 30 | low | Appropriate complexity | crates/overlord/src/lavish/runtime.rs ensure (l.361-~445) | Long function with sequential start phases (`r5-complex-daemon-5`) | open |
| 39 | 30 | low | Appropriate complexity | crates/overlord/src/vault/run.rs: pub async fn run (lines 337-440) | Long function mixing abstraction levels (env assembly, isolation env rewrite, process spawn, stdin … (`r5-complex-node-1`) | open |
| 40 | 30 | low | Appropriate complexity | crates/overlord/src/node/node_vault.rs: NodeVault::grant (lines 584-682) | Long async function with nested approval/sign-in decision tree and duplicated reuse check (`r5-complex-node-4`) | open |
| 41 | 30 | low | Appropriate complexity | crates/overlord/src/upgrade/advise.rs: advise_pass (lines 524-610) | Long function with computed nested tail and three tiers of derived state (`r5-complex-node-5`) | open |
| 42 | 30 | low | Appropriate complexity | crates/overlord/src/swarm/waits.rs: settle_group (lines 824-910) | Long function with 7 parameters running three phases and a dynamic-SQL closure (`r5-complex-orch-2`) | open |
| 43 | 30 | low | Appropriate complexity | web/src/features/chat/SessionChat.tsx: SessionChat (lines 41-285) | Long component with many concerns and 13 hooks (`r5-complex-web-2`) | open |
| 44 | 30 | low | Appropriate complexity | web/src/features/browser/BrowserLiveView.tsx: BrowserScreen (lines 181-368) | Component with six input handlers and mutable refs in one scope (`r5-complex-web-6`) | open |
| 45 | 30 | low | Dead code and unused artifacts | crates/overlord/src/api/routes/plugin_v1.rs ImplicitPermission::ALL (l.51-55) | Production pub const reached only by tests (ungated) (`r5-dead-api-1`) | open |
| 46 | 30 | low | Dead code and unused artifacts | crates/overlord/src/lavish/adapter.rs SDK_MESSAGES_USED (lines 27-36) | Production export used only by its own inline test (ungated test oracle) (`r5-dead-daemon-1`) | open |
| 47 | 30 | low | Dead code and unused artifacts | crates/overlord/src/upgrade/release.rs: POLL_SECONDS (l.29-35) | Unreferenced export (constant with no reader, not even in tests) (`r5-dead-node-1`) | open |
| 48 | 30 | low | Dead code and unused artifacts | crates/overlord-core/src/json.rs: print_line (lines 19-23); `use std::io::Write as _;` (line 8) | Unreferenced public function (and the import that exists only for it) (`r5-dead-rustlib-1`) | open |
| 49 | 30 | low | Design principle adherence | crates/overlord/src/cli/mod.rs json (l.293-295) vs cli/api.rs:82, cli/ask.rs:96,123, cli/cron.rs:60, cli/guar… | Duplicated logic (DRY): cli::json helper bypassed; Output::Json(serde_json::to_value(..)) re-spelle… (`r5-design-api-2`) | open |
| 50 | 30 | low | Design principle adherence | crates/overlord/src/sweeper/pass.rs minutes_to_seconds (l.102-111, used l.168, l.245); crates/overlord/src/re… | Duplicated logic (DRY): stored-minutes-to-seconds conversion still inlined beside store::stored::st… (`r5-design-daemon-2`) | open |
| 51 | 30 | low | Design principle adherence | crates/overlord/src/upgrade/run.rs:1-1324 (non-test part) | SRP Violation: upgrade/run.rs mixes the CLI verbs, the apply/flip/rollback sequence, Vigie lifecycl… (`r5-design-node-1`) | open |
| 52 | 30 | low | Design principle adherence | crates/overlord-core/src/exec.rs l.393-395 (pipe reader), l.415 (bytes), l.748-750 and l.758-760 (FakeExec); … | Duplicated logic (DRY): poison-tolerant mutex locking inlined across the library crates while the h… (`r5-design-rustlib-2`) | open |
| 53 | 28 | low | Dead code and unused artifacts | crates/overlord/src/telemetry/attributes.rs ATTR_KEYS (lines 39-66) | Production export used only by tests (ungated test oracle) (`r5-dead-daemon-2`) | open |
| 54 | 25 | low | Architecture coherence | crates/overlord/src/api/auth/sessions.rs:10 (pub use crate::web_sessions::{ABSOLUTE_SECONDS, live_session}), … | Split ownership of web_sessions with a re-export path: the API's session module re-exports web_sess… (`r5-arch-api-3`) | open |
| 55 | 25 | low | Architecture coherence | crates/overlord/src/vigie/reconcile.rs:69-74; telemetry/gauges.rs:40-43; memory/corpus.rs:144-146; supervisor… | Leaky abstraction / shotgun surgery: subjects (tickets) table read by raw SQL outside store/ (`r5-arch-daemon-1`) | open |
| 56 | 25 | low | Architecture coherence | crates/overlord/src/rpc/backend.rs:21 (pub use crate::future::BoxFuture); importers: api/setup.rs:14, ci_main… | Misplaced shared type: BoxFuture still reached through rpc::backend re-export (`r5-arch-daemon-3`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 57 | 25 | low | Architecture coherence | crates/overlord/src/github_broker.rs:source_for_daemon (lines 131-160, call at ~138: crate::guard::session::s… | Inverted layering / second state-dir resolver: daemon token broker resolves the state dir through t… (`r5-arch-node-2`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 58 | 25 | low | Architecture coherence | crates/overlord-db/src/lib.rs:475-520 (static TEMPLATE, pub fn testdb) | Test fixture shipped in the production library (`r5-arch-rustlib-2`) | open |
| 59 | 25 | low | Architecture coherence | web/src/lib/visitState.ts:2 (import { composerDrafts } from "@/features/chat/drafts"), used at :13, :18, :23,… | Layer inversion reintroduced by round 4: shared lib/ depends on a feature module (lib/visitState ->… (`r5-arch-web-1`) | open |
| 60 | 25 | low | Code clarity | crates/overlord/src/api/http.rs:26-44 (enum Principal: Child, Session); crates/overlord/src/caller.rs:29-36 (… | Inconsistent terminology: two `Principal` enums whose `Session` variants mean different things (`r5-clarity-api-1`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 61 | 25 | low | Code clarity | crates/overlord-db/src/lib.rs:292-306 (wal) | Unnamed retry interval beside named ones (`r5-clarity-rustlib-3`) | open |
| 62 | 25 | low | Code clarity | web/src/features/usage/UsageLine.tsx:35-45 gaugeTone | Magic numbers in colour-ramp logic (`r5-clarity-web-2`) | open |
| 63 | 25 | low | Appropriate complexity | crates/overlord/src/merge/ci_red.rs: tell_red_checks (lines 170-266) | Long function mixing record, holder notice and orchestrator notice, nesting 5 deep, 6 parameters (`r5-complex-orch-1`) | open |
| 64 | 25 | low | Appropriate complexity | crates/overlord/src/merge/land.rs: merge (lines 612-695) | Long function with nested squash-message block and 7 parameters (`r5-complex-orch-3`) | open |
| 65 | 25 | low | Dead code and unused artifacts | web/package.json dependencies["match-sorter"] (line 52) | Unused runtime dependency: web declares a package only @overlord/core imports (`r5-dead-web-1`) | open |
| 66 | 25 | low | Design principle adherence | crates/overlord/src/supervisor/stagnation.rs mtime_of (l.582-590); crates/overlord/src/memory/index.rs mtime_… | Duplicated logic (DRY): a file's mtime as epoch time re-derived at every call site, in three differ… (`r5-design-daemon-1`) | open |
| 67 | 25 | low | Design principle adherence | web/src/features/settings/McpServers.tsx Field (l.291-308) vs web/src/features/setup/Field.tsx Field (l.15-55… | Duplicated logic (DRY): a second labelled-field component with a weaker id scheme (`r5-design-web-2`) | open |
| 68 | 22 | low | Architecture coherence | crates/overlord-core/src/processes/load.rs:6 (use crate::guard::rules::context::assignment); crates/overlord-… | Circular module dependency: core::processes and core::guard import each other (`r5-arch-rustlib-1`) | open |
| 69 | 22 | low | Code clarity | crates/overlord/src/pins.rs:530 (checked_body), :557 (checked), :630 (default_expiry), call sites :1092, :119… | Boolean flag parameters whose call sites read as bare true/false (`r5-clarity-daemon-3`) | open |
| 70 | 22 | low | Code clarity | crates/overlord/src/reviewer/requests.rs:170; crates/overlord/src/supervisor/push.rs:60, :75 | Magic numbers: short-sha length 7 spelled inline (`r5-clarity-daemon-7`) | open |
| 71 | 22 | low | Code clarity | crates/overlord/src/merge/ladder.rs:294 minutes_as_seconds; store/sessions.rs:275 seconds; swarm/self_close.r… | Magic number and duplicated unit conversion: minutes to seconds (60) re-implemented under different… (`r5-clarity-orch-2`) | open |
| 72 | 22 | low | Code clarity | crates/overlord-db/src/state/kinds.rs:216 (opt_str) and crates/overlord-db/src/state/upgrade_fold.rs:145 (opt) | Same helper under two names (`r5-clarity-rustlib-5`) | open |
| 73 | 22 | low | Code clarity | web/src/features/shell/MainOffline.tsx:40 | Unnamed magic literal in render logic (`r5-clarity-web-3`) | open |
| 74 | 22 | low | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: handshake_steps (lines ~695-790) | Long function with sequential phases and repeated re-lock/re-lookup of the same entry (`r5-complex-api-3`) | open |
| 75 | 22 | low | Appropriate complexity | crates/overlord-core/src/ticket_history.rs: slot_event_entry (7 params), merge_event_entry (6), review_entry … | High parameter count with a data clump (ts, kind, detail, source) (`r5-complex-rustlib-2`) | open |
| 76 | 20 | low | Architecture coherence | crates/overlord/src/api/routes/panel/mod.rs: FootprintRunning (l.39-40), PanelSeams.footprint_running (l.46);… | Domain type defined in an HTTP route module and imported by the daemon's composition root; duplicat… (`r5-arch-api-2`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 77 | 20 | low | Architecture coherence | crates/overlord-core/src/log_sink.rs (whole module); crates/overlord-core/src/state.rs:4-5,11 (pub use crate:… | Misplaced ownership: the binary's per-thread log routing lives in the shared core crate, reached th… (`r5-arch-rustlib-4`) | open |
| 78 | 20 | low | Code clarity | crates/overlord/src/api/http.rs:53-60 (struct Caller { ip, project, from_web_session }) | Same type name, different concepts: `Caller` (`r5-clarity-api-5`) | open |
| 79 | 20 | low | Code clarity | crates/overlord/src/upgrade/run.rs: health_commit (511) and vigie_version (900) | Magic number repeated (`r5-clarity-node-3`) | open |
| 80 | 20 | low | Code clarity | crates/overlord/src/browser/mux.rs:860 (start_cast); browser/http.rs:130; browser/gateway.rs:88 | Magic numbers in logic (`r5-clarity-node-4`) | open |
| 81 | 20 | low | Code clarity | crates/overlord-core/src/exec.rs:389 (capture) and :687; :576 and :591 (run poll loop) | Repeated unnamed buffer size and backoff bounds (`r5-clarity-rustlib-4`) | open |
| 82 | 20 | low | Appropriate complexity | crates/overlord/src/browser/mux.rs: Mux::client (lines 461-540) | Long function with sequential guard phases and nested match for early-return errors (`r5-complex-node-3`) | open |
| 83 | 20 | low | Appropriate complexity | crates/overlord-core/src/exec.rs: RealExec::run_async (lines ~603-672) | Long function mixing abstraction levels (spawn, stdin writer, pipe readers, select loop, shutdown) (`r5-complex-rustlib-1`) | open |
| 84 | 20 | low | State management | crates/overlord/src/isolation/mod.rs: static DAEMON (l.63), daemon_isolation (l.67-71), daemon_spawner (l.75-… | Mutable globals chained by call order (getter that initializes; set-once static read through a side… (`r5-state-api-2`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 85 | 20 | low | State management | crates/overlord/src/browser/mux.rs: Mux.contexts (insert at ~751, no remove) | Index entry never removed (`r5-state-node-3`) | open |
| 86 | 20 | low | State management | crates/overlord/src/swarm/pr_facts.rs PrMemory / refresh_due_prs (l.55, 443-480, 681) | Unbounded long-lived in-memory map (`r5-state-orch-2`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 87 | 18 | low | Code clarity | crates/overlord/src/watch429/pass.rs:43 (MAC_FAILURES), :159-164 (number), :181 (mac_state), :241-262 (record… | Misleading types: a whole count of failed reads carried as f64 with float equality (`r5-clarity-daemon-4`) | open |
| 88 | 18 | low | Code clarity | crates/overlord/src/swarm/launch.rs:31 Starting.main vs :87,112,136 main_session; :113-115 fixed_for `main_se… | Inconsistent terminology: one flag under two names, and a flag name shadowing a name value (`r5-clarity-orch-5`) | open |
| 89 | 18 | low | Code clarity | crates/overlord-db/src/state/fold.rs:79 (evolve), :67-75 (min_row) | Cryptic single-letter names for domain values (`r5-clarity-rustlib-6`) | open |
| 90 | 18 | low | Appropriate complexity | crates/overlord/src/rpc/supervisor/mod.rs: Supervisor::watch (lines ~1301-1405) | Long async function interleaving lock scopes, network requests and early-return error cleanup (`r5-complex-api-2`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 91 | 18 | low | Appropriate complexity | crates/overlord/src/secrets/store.rs SecretStore::write (l.273, 7 params incl. self), put (l.332, 7 params); … | High parameter count with a recurring clump (scope, name) (`r5-complex-daemon-6`) | open |
| 92 | 18 | low | Appropriate complexity | crates/overlord-core/src/prompt_layer.rs: apply (~lines 226-292) | Long function interleaving two passes with inline field-by-field construction (`r5-complex-rustlib-4`) | open |
| 93 | 18 | low | State management | crates/overlord/src/upgrade/advise.rs: static CHECKED_SINCE_START, AdviseDeps::of (line ~175) | Process-global mutable flag injected through deps (`r5-state-node-2`) | open |
| 94 | 15 | low | Architecture coherence | crates/overlord/src/daemon/boot.rs (Pass, Restore, OpenSwarm), daemon/events.rs (publish, DaemonEvent), daemo… | Domain subsystems depend on the daemon runtime module (circular daemon <-> domain) (`r5-arch-daemon-4`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 95 | 15 | low | Architecture coherence | crates/overlord-core/src/state.rs:4-5,12 (pub use crate::time::{TZ, hhmm, iso, iso_millis, parse_ts, timestam… | Two import paths for one concept: round 4 moved the time helpers to core::time but every caller sti… (`r5-arch-rustlib-5`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 96 | 15 | low | Code clarity | crates/overlord/src/vocab.rs:1, :213; crates/overlord/src/backup/mod.rs:38; crates/overlord/src/backup/naming… | Misleading docs: items defined by their removed TypeScript ancestor (round-1 clarity-rustlib-3 / r3… (`r5-clarity-daemon-5`) | open |
| 97 | 15 | low | Code clarity | crates/overlord/src/vault/template.rs:23-26 (parse_duration); crates/overlord/src/node/node_vault.rs:233 (dur… | Magic number: seconds per hour/minute scattered (`r5-clarity-node-5`) | open |
| 98 | 15 | low | Code clarity | web/src/features/chat/navigator/looks.ts blocks() (≈lines 233-256) and code() (`Math.max(h, 4)`) | Magic ratios in drawing code (`r5-clarity-web-4`) | open |
| 99 | 15 | low | Code clarity | web/src/components/ImageViewer.tsx:241-247 doubled() | Magic threshold / cryptic single-letter names (`r5-clarity-web-5`) | open |
| 100 | 15 | low | Appropriate complexity | crates/overlord/src/cli/mod.rs: run_leaf (7 params); cli/subject.rs: declare (7); cli/secret.rs: import_secre… | Parameter lists over the threshold (data clumps) (`r5-complex-api-7`) | open |
| 101 | 15 | low | Appropriate complexity | crates/overlord/src/node/move.rs: back (line ~960); crates/overlord/src/vault/run.rs: start/start_as (lines 1… | High parameter count, related values travelling together (`r5-complex-node-6`) | open |
| 102 | 15 | low | Appropriate complexity | crates/overlord/src/merge/report_pins.rs: pin_reports, pin_one; merge/facts.rs: save_head_facts; merge/train/… | Positional parameter lists of 8 suppressed with clippy allow (`r5-complex-orch-4`) | open |
| 103 | 15 | low | Appropriate complexity | crates/overlord-core/src/guard/rules/git.rs: parse_push_args (~lines 841-912) | Long if/else-if option parser with 12 branches and a manual index cursor (`r5-complex-rustlib-3`) | open |
| 104 | 15 | low | Appropriate complexity | crates/overlord-db/src/state/replay.rs: replay_check (lines 54-121) | Repeated inline diff construction inside nested loop (`r5-complex-rustlib-5`) | open |
| 105 | 15 | low | Appropriate complexity | web/src/features/usage/useAccountMoves.tsx: moveOf (lines ~48-100) | Large handler factory with inline closures nested four deep (`r5-complex-web-5`) | open |
| 106 | 15 | low | Design principle adherence | crates/overlord/src/secrets/store.rs whole_seconds (l.76-88); crates/overlord/src/ci_main/decide.rs l.6, l.69… | Misplaced shared helper / duplicated logic: the secrets store's private INTEGER-timestamp conventio… (`r5-design-daemon-3`) | open |
| 107 | 15 | low | State management | crates/overlord/src/api/routes/titles.rs: TitlesSeams.titler (l.27-31), titler (l.37-43); rooted in api/mod.r… | Long-lived runtime cache stored in the test-seam struct (`r5-state-api-3`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 108 | 15 | low | State management | crates/overlord/src/github_app/daemon.rs: static SHARED / DaemonGithub::shared | Mutable global cache with hidden env dependency (`r5-state-node-1`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 109 | 12 | low | Architecture coherence | crates/overlord/src/plugins/api.rs:21, plugins/frame.rs:22, plugins/github.rs:30, plugins/transcript.rs:11, v… | Inverted layering: feature modules depend on the HTTP layer (`r5-arch-daemon-5`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 110 | 12 | low | Architecture coherence | crates/overlord-core/src/placement.rs:22 (use overlord_node_proto::NodeId); crates/overlord-core/Cargo.toml (… | Low cohesion of the shared core crate: daemon-only placement rules force core to depend on the node… (`r5-arch-rustlib-3`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 111 | 12 | low | Code clarity | crates/overlord/src/mcp_auth/pass.rs:156 (check_every) | Misleading names: check_* that validates nothing (`r5-clarity-daemon-6`) | open |
| 112 | 12 | low | Code clarity | crates/overlord/src/node/placed.rs:215,306,386; node/offline.rs:133 | Cryptic name (`r5-clarity-node-6`) | open |
| 113 | 12 | low | Appropriate complexity | crates/overlord/src/client.rs run (l.136); crates/overlord/src/vigie/handoff.rs hand_off (l.133); crates/over… | High parameter count (`r5-complex-daemon-7`) | open |
| 114 | 12 | low | State management | crates/overlord/src/omp.rs: static READY, ready(), refresh_readiness (lines ~221-245); wired at api/mod.rs:37… | Mutable process-global written by one task and read through an injected seam (`r5-state-daemon-2`) | open (not fixable safely: touches off-limits files or changes behaviour) |
| 115 | 12 | low | State management | crates/overlord-core/src/state.rs: static FORBIDDEN, StateDir::forbid, refuse_live (line ~33), StateDir::reso… | Mutable global read by a function whose signature hides it (`r5-state-rustlib-1`) | open (not fixable safely: touches off-limits files or changes behaviour) |

## Findings in detail

### r5-state-daemon-1

- **Category**: State management
- **Pattern**: Cache that memoises transient failures and holds a lock across a blocking call
- **Location**: crates/overlord/src/footprint/ranked_for.rs: FootprintDoor::root (lines ~66-75), roots field
- **Evidence**: root() takes lock(&self.roots), on a miss runs (self.opts.root_of)(cwd) -- git_root_of -> repo_root_of (footprint/git.rs:15-36) which spawns `git -C cwd rev-parse --git-common-dir` -- with the mutex still held, then inserts the result even when it is None. repo_root_of returns None for non-zero exit, timed_out, aborted and canonicalize failure, so a cwd that was not yet a checkout (or a git call that timed out once) is remembered as 'no repository' for the life of the daemon; the doc comment says 'a request's cwd keeps its repository for the process's life'. The map is also keyed by every cwd ever asked and never pruned.
- **Verification**: BUG: footprint/ranked_for.rs root() holds the roots mutex across (root_of)(cwd), a `git rev-parse` subprocess (footprint/git.rs:15-36), and inserts None results (git failure, timeout, not-yet-checkout) permanently, so a cwd later turned into a checkout stays unranked until restart and a slow git call blocks all cwds. The negative caching is pinned by a test at ranked_for.rs ~140-155 (asserts one root_of call for /nowhere), so the fix (cache only Some, run outside the lock) needs that test amended; hence not strictly behaviour-preserving.
- **Impact**: After `git init`/clone into a cwd the process queue priced as unranked, ranked_for keeps returning Vec::new() and status_of returns None until overlordd restarts; a slow git call for one cwd blocks ranked_for/status_of for all other cwds (the process pass and the panel) because the mutex is held across the subprocess.
- **Refactor direction**: Cache only Some(root) (or negative results with a short TTL via the injected clock), and run root_of outside the lock (check, drop, run, re-lock insert).
- **Severity & priority**: medium (reported medium), priority 50, confidence 0.85, fixable safely: no
- **Status**: open

### r5-complex-web-1

- **Category**: Appropriate complexity
- **Pattern**: Long component mixing scroll anchoring, send-follow, minimap fill and floating-bar state with rendering
- **Location**: web/src/features/chat/Transcript.tsx: Transcript (lines 284-540)
- **Evidence**: One 257-line function, 14 destructured props, ~44 decision points. Lines 284-380 hold five unrelated concerns inline: transcript model, send-triggered scrollToEnd effect, floating-button state (inside/navButton), the keepTopRow/earlier/fillMinimap callbacks with a kept ref and a biome-ignored useLayoutEffect restoring the top row on `above`, then ~160 lines of JSX with an inline onScroll closure.
- **Verification**: Transcript.tsx:284-541 is one function; the kept ref, keepTopRow, earlier, fillMinimap and the biome-ignored useLayoutEffect on `above` (about 346-380) sit inline with the send-follow effect (320-326) and the JSX, as cited. Not off-limits (not in held5.tsv). Extracting the keep-top-row hook is behaviour-preserving if hook order and the layout-effect timing are kept; the round-4 memo decline does not cover this. Pure refactor, not a BUG.
- **Impact**: The scroll-restore logic (kept ref + keepTopRow + layout effect keyed on `above`) cannot be read or tested apart from the 160 lines of JSX; changing one concern risks the others, and the biome-ignore hides the dependency contract.
- **Refactor direction**: Extract a `useKeepTopRow(view, content, above, loadEarlier, following)` hook returning {earlier, fillMinimap}, and a `useSendFollow(sends, scrollToEnd)` hook; keep Transcript as composition + JSX.
- **Severity & priority**: medium (reported medium), priority 45, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-web-3

- **Category**: Appropriate complexity
- **Pattern**: Long component: scroll preservation, pill counting, keyboard handling and layout in one body
- **Location**: web/src/features/sessions/TicketHistory.tsx: TicketHistory (lines 550-718)
- **Evidence**: 168-line function with ~27 decision points; a layout effect (about 582-596) that preserves scroll offset and counts unseen entries via three refs, two scroller callback refs switched on `phone`, onScroll/end/toggle closures, and an inline onKeyDown (671-685) and onGo (658-663) nested in JSX at 6+ levels of indentation.
- **Verification**: TicketHistory.tsx:550-718 is one component. It has the scroll-preserving layout effect with refs height/newestSeen (about 582-596), the phone/desktop scroller callback refs, and inline handlers in the JSX. The file is not off-limits. Moving the scroll refs and effect into a hook is feasible, but it must keep the effect running every render (no deps array) and the ref order. Refactor only.
- **Impact**: The phone/desktop scroller switch and the prepend-preservation effect are entangled with presentation; the nested inline handlers are only reachable through the rendered section.
- **Refactor direction**: Extract `useHistoryScroll(history, phone, split)` returning {holdScroller, holdPanel, onScroll, pill, goTop, end} and a `onHistoryKey` helper; keep the component to composition.
- **Severity & priority**: medium (reported medium), priority 35, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-design-orch-1

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): poison-tolerant mutex lock re-written inline beside crate::locks::lock
- **Location**: crates/overlord/src/merge/attach.rs fn lock (L32-34); merge/facts.rs L425, L441, L473; merge/mass_deletion.rs L283; merge/report_pins.rs L249; swarm/mod.rs Swarm::db (L160-162)
- **Evidence**: crate::locks (round 4) is documented as 'The crate's one way to take a std mutex' and is imported by ~30 modules (api/*, cli/*, cron/*, daemon/*, store/asks.rs `fn db(&self) { lock(&self.db) }`, ...). In the orch slice, merge/attach.rs still defines its own private `fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> { db.lock().unwrap_or_else(PoisonError::into_inner) }` (used at L45, 60, 89, 91, 93, 110, 350, 351), and merge/facts.rs (3 sites), merge/mass_deletion.rs, merge/report_pins.rs and swarm/mod.rs Swarm::db each inline `.lock().unwrap_or_else(PoisonError::into_inner)`, importing PoisonError only for that. Outside this slice the same residue remains in ci_main/pass.rs:157 and upgrade/run.rs:51.
- **Verification**: merge/attach.rs:32-34 defines a private lock identical to crate::locks::lock (locks.rs:6-8); inline poison-tolerant locks remain at merge/facts.rs:425,441,473, mass_deletion.rs:283, report_pins.rs:249, swarm/mod.rs:161 (none off-limits). Replacing with crate::locks::lock is behaviour-identical and mechanical (api/mod.rs:240 is off-limits, ci_main/pass.rs:157, upgrade/run.rs:51 also residue, cli/supervisor.rs:24 too).
- **Impact**: Two conventions for the same operation: a change to the lock policy (e.g. logging a recovered poison) lands in crate::locks and silently misses these seven sites, including Swarm::db, the lock every swarm pass takes.
- **Refactor direction**: Delete merge/attach.rs::lock and replace each inline `.lock().unwrap_or_else(PoisonError::into_inner)` with `crate::locks::lock(&mutex)`; drop the PoisonError imports.
- **Severity & priority**: low (reported low), priority 55, confidence 0.95, fixable safely: yes
- **Status**: open

### r5-design-node-3

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: hand-rolled fixed-sibling temp-file-and-rename writes instead of crate::atomic_file::write (remaining sites of round-4 r4-design-node-4)
- **Location**: crates/overlord/src/upgrade/release.rs:494-505 (latest.json write); crates/overlord/src/upgrade/run.rs:822-838 point_vigie_plist
- **Evidence**: release.rs writes `<latest>.json.tmp` with std::fs::write then std::fs::rename, no cleanup on failure. point_vigie_plist builds `<plist>.tmp`, writes, copies the old file's permissions, renames, and removes the temp on error. atomic_file.rs documents itself as 'The crate's one whole-file write' and already provides a per-process unique temp name (temp_beside), the optional mode and cleanup on failure. Round 4 converted node/follow.rs write_marker and upgrade/core_job.rs to it (core_job.rs:101 now calls atomic_file::write) but left these two.
- **Verification**: upgrade/release.rs:494-505 writes a fixed `.json.tmp` sibling with no cleanup on failed rename, and run.rs:822-838 point_vigie_plist does the same with `<plist>.tmp`; atomic_file::write (atomic_file.rs:29, per-process unique temp, cleanup at :54) already provides this. Neither file is held. Fix is small: call atomic_file::write, passing the plist's mode, and keep the error messages.
- **Impact**: release.rs leaves a stale .json.tmp on a failed rename, and both share one fixed temp path per target, so two concurrent writers (the daemon's latest-release check and a CLI `overlord upgrade`) can interleave on the same temp file.
- **Refactor direction**: release.rs: crate::atomic_file::write(&file, format!("{}\n", json!(latest)).as_bytes(), None) after create_dir_all. point_vigie_plist: crate::atomic_file::write(plist, &out, mode.map(|m| m.mode() & 0o7777)) mapping the io::Error to the current message.
- **Severity & priority**: low (reported low), priority 50, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-arch-daemon-2

- **Category**: Architecture coherence
- **Pattern**: Duplicated store query in a feature module
- **Location**: crates/overlord/src/ci_main/pass.rs:160-180 (open_ticket)
- **Evidence**: open_ticket runs `SELECT slug, session FROM subjects WHERE workspace=? AND slug LIKE ? AND closed_ts IS NULL ORDER BY created_ts DESC LIMIT 1` with SLUG_PREFIX; identical to store::tickets::newest_open_with_prefix (store/tickets.rs:82-96), which watch429/ticket.rs:142 already uses for the same purpose. The file also defines a private `fn lock(db:&Mutex<Db>)` (line ~160) restating the poison-tolerant helper crate::locks::lock.
- **Verification**: ci_main/pass.rs:167-182 open_ticket runs the same SQL as store::tickets::newest_open_with_prefix (store/tickets.rs:80-96), and pass.rs:156 lock duplicates crate::locks::lock (locks.rs:6). Replacing the body with the store call mapped into OpenTicket and dropping the private lock is trivially behaviour-preserving.
- **Impact**: Two copies of the same ticket-ownership query; ci_main reaches into the subjects table directly.
- **Refactor direction**: Replace open_ticket's body with newest_open_with_prefix mapped into OpenTicket; use crate::locks::lock.
- **Severity & priority**: low (reported low), priority 45, confidence 0.95, fixable safely: yes
- **Status**: open

### r5-clarity-rustlib-1

- **Category**: Code clarity
- **Pattern**: Magic number duplicating a named limit
- **Location**: crates/overlord-node-proto/src/vault.rs:150-151 (VaultCall::Grant.reason)
- **Evidence**: `#[schemars(length(min = 1, max = 200))] reason: String` and its doc say '1 to 200 characters' as literals, while the same limit is the named constant `REASON_MAX_CHARS: usize = 200` in crates/overlord/src/vault/template.rs:10, which validates it at runtime (template.rs:40-45). The neighbouring fields of the same variant use named constants (`GRANT_MIN_S`, `GRANT_MAX_S`, `GRANT_ITEMS_MAX`).
- **Verification**: node-proto vault.rs:150-151 hardcodes 200 in the schemars attribute and doc, while the limit exists as two other constants: template.rs:10 and node_vault.rs:69 (REASON_MAX_CHARS), each used by its own check. Three independent literals can drift; the schema is published. Fix: one GRANT_REASON_MAX_CHARS in node-proto used by all (schemars accepts consts, as GRANT_ITEMS_MAX at :159). Not a runtime bug today, so low.
- **Impact**: The wire schema's limit and the runtime check are two independent literals; changing one silently desynchronises the published JSON schema from what the central accepts.
- **Refactor direction**: Define `GRANT_REASON_MAX_CHARS` in overlord-node-proto/src/vault.rs beside the other GRANT_* limits, use it in the schemars attribute, and make crates/overlord/src/vault/template.rs use it instead of its own REASON_MAX_CHARS.
- **Severity & priority**: low (reported medium), priority 45, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-orch-1

- **Category**: Code clarity
- **Pattern**: Magic strings: wait-fact kinds as bare literals
- **Location**: crates/overlord/src/swarm/waits.rs:130,145-146,153,159,232,339,627,642,660,714 (parse_fact, Fact.kind); swarm/waiting_on.rs:200-201,428 (wait_words)
- **Evidence**: Fact.kind is &'static str whose values merged/live/main are repeated as literals in ~13 comparisons and match arms across waits.rs and waiting_on.rs, while the fourth kind (node) already has the named constant crate::node::offline::WAIT_KIND used beside them (waits.rs:660 `kind == "main" || kind == WAIT_KIND`). Only the doc comment on Fact (line 72) lists the closed set; a typo in any comparison compiles and silently never matches. wait_words falls through `_ =>` to 'the main session's answer' for any unknown kind.
- **Verification**: swarm/waits.rs:130,145-146,153,159,232,339,627,642,714 and waiting_on.rs:200-201,428 compare Fact.kind/row.kind against bare "merged"/"live"/"main" literals while the node kind uses crate::node::offline::WAIT_KIND (waits.rs:137,241,660); kind is a free &'static str/String so a typo compiles. Neither file is off-limits. Fix by named consts (or enum with as_str) with identical DB strings; wait_words `_ =>` fallthrough must keep its output. Not a behaviour bug.
- **Impact**: Mixed named/literal convention for one closed vocabulary; a misspelt kind in a new comparison is silently false, and the closed set is only discoverable from prose.
- **Refactor direction**: Introduce a WaitKind enum (Merged, Live, Main, Node) or at least named consts next to Fact, give it as_str/parse for the DB column, and replace the literals and the `_ =>` fall-through with exhaustive matches.
- **Severity & priority**: low (reported medium), priority 40, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-clarity-web-1

- **Category**: Code clarity
- **Pattern**: Magic number duplicated from a named constant
- **Location**: web/src/features/shell/RestartDialog.tsx:47 (lost-phase description)
- **Evidence**: The copy hard-codes "within 90 seconds" while the real wait is RESTART_TIMEOUT_MS = 90_000 in packages/core/src/restart/restart.ts:9, and the dialog also accepts a `timing` override (line 31). Changing the constant leaves the message false.
- **Verification**: RestartDialog.tsx:47 hard-codes "90 seconds" while packages/core/src/restart/restart.ts:9 defines RESTART_TIMEOUT_MS = 90_000; the copy would go stale if the constant changes. Deriving the number from the constant keeps identical text today. Drift risk only, not a current bug; downgraded to low.
- **Impact**: The message silently drifts from the actual timeout; the number's source is not discoverable from the dialog.
- **Refactor direction**: Derive the seconds from (timing ?? default).timeoutMs / 1000 (export the default timing or have the hook return timeoutMs) and interpolate it into the string.
- **Severity & priority**: low (reported medium), priority 40, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-complex-web-4

- **Category**: Appropriate complexity
- **Pattern**: Single hook builds toolbar and body JSX with repeated compound conditions
- **Location**: web/src/features/table/useDataTable.tsx: useDataTable (lines 151-276)
- **Evidence**: 126-line function, ~21 decision points; destructures 14 options and 6 toolbarOptions fields; `chosen.length === 0 || bulk === undefined` is evaluated twice for SelectionBar (actions and state) and again as `chosen.length > 0 && bulk !== undefined` in the return; nested ternary for NoRows/TableGrid.
- **Verification**: useDataTable.tsx:244 and :254 test `chosen.length === 0 || bulk === undefined`, and :274 tests the negation as `chosen.length > 0 && bulk !== undefined`. The three copies of one rule are logically equivalent today, so this is not a BUG. Computing a single `barOn` const is trivial and output-preserving. The proposed DataBody/DataToolbar extraction is optional; the const alone fixes the duplication.
- **Impact**: The 'selection bar active' rule exists in three differently written copies; editing one silently desynchronises the bar content, its state and the reported selectionHeight.
- **Refactor direction**: Compute `const barOn = chosen.length > 0 && bulk !== undefined` once and use it in all three places; extract `<DataBody>` and `<DataToolbar>` components taking the model.
- **Severity & priority**: low (reported low), priority 40, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-dead-api-2

- **Category**: Dead code and unused artifacts
- **Pattern**: Orphan file (tracked, never compiled)
- **Location**: crates/overlord/src/cli/notify.rs (whole file, 40 lines: notify_verb, notify_sync_verb, register)
- **Evidence**: No `mod notify` declares it: rg "mod notify|notify\.rs" over crates/overlord/src finds nothing, and cli/mod.rs never mentions notify. The file imports crate::notify::ntfy::notify and crate::notify::sync::notify_sync, but no crate::notify module exists (no src/notify*, no `pub mod notify` in lib.rs), so it could not compile if it were declared. The verbs it registers are served elsewhere: cli/tree.rs:856 and :860 declare `notify` and `notify-sync`, cli/tools.rs:296-297 lists `notify` as vigie(...) (forwarded to Vigie), and cli/access.rs:32 and :188 classify both. git log shows the file unchanged since caf56bd63 (initial snapshot).
- **Verification**: crates/overlord/src/cli/notify.rs is tracked but cli/mod.rs (lines 11-43) has no `mod notify` and no #[path] refers to it; the crate::notify module it imports does not exist, so it is never compiled. The verbs are served via tree.rs/tools.rs. Deleting the file is behaviour-neutral.
- **Impact**: It looks like the live implementation of `overlord notify`/`notify-sync` (doc comments, a register fn), so a reader or agent may edit it expecting an effect, or add `mod notify` and break the build on the missing crate::notify module.
- **Refactor direction**: Delete crates/overlord/src/cli/notify.rs. The verbs stay served through Vigie forwarding (tools.rs vigie entry, tree.rs stubs).
- **Severity & priority**: low (reported low), priority 40, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-state-orch-1

- **Category**: State management
- **Pattern**: Shared mutable state accessed through bypassed canonical helper (poison-tolerant lock spelled five ways)
- **Location**: crates/overlord/src/merge/attach.rs fn lock (l.32); merge/facts.rs l.425,441,473; merge/mass_deletion.rs l.283; merge/report_pins.rs l.249; swarm/mod.rs Swarm::db l.161
- **Evidence**: crate::locks::lock is 'the crate's one way to take a std mutex' (locks.rs), yet these sites re-spell db.lock().unwrap_or_else(PoisonError::into_inner); merge/attach.rs defines a private `lock(db: &Mutex<Db>)` that is a byte-for-byte copy of it, used ~20 times in that file.
- **Verification**: merge/attach.rs:32-34 defines a private lock identical to crate::locks::lock (locks.rs:7), and the same spelling recurs at merge/facts.rs:425,441,473, mass_deletion.rs:283, report_pins.rs:249 and swarm/mod.rs:161; none of these files is off-limits. Replacing them with crate::locks::lock is behaviour-preserving.
- **Impact**: The poison policy of the shared Db mutex lives in several places; changing it (or logging a poisoning) means finding each spelling, and the private `lock` shadows the crate helper's name inside merge::attach.
- **Refactor direction**: Delete the private lock in merge/attach.rs and call crate::locks::lock at the other sites (Swarm::db becomes crate::locks::lock(&self.db)).
- **Severity & priority**: low (reported low), priority 40, confidence 0.95, fixable safely: yes
- **Status**: open

### r5-arch-node-1

- **Category**: Architecture coherence
- **Pattern**: God module (still present; round-1 design-daemon-4 was deferred while upgrade/** was held, the file is now free)
- **Location**: crates/overlord/src/upgrade/run.rs:1-1324 (non-test part)
- **Evidence**: One module holds the `overlord upgrade` verb entry points (cancel_run 244, request_hand_off 287, hand_off_run 340, resolve 358, upgrade 393, rollback_run 427, record_apply 451), overlordd quiesce over HTTP (origin 496, quiesce_daemon 526), release fetch and ApplyDeps wiring (real_fetch 577, ApplyDeps 628, apply_deps 657), launchd job templates and kickstart (templates 693, place_job_script 719, kickstart/kickstart_label 731-736, loaded/plan_templates 1037-1110), the whole Vigie lifecycle (VIGIE_JOB_LABEL 766, pinned_vigie 769, vigie_plist 779, point_vigie_plist 790 editing a plist, reload_vigie 845, vigie_seen 868, vigie_version 892, ensure_vigie 916, restore_vigie 964), and the apply/flip/health/commit/rollback sequence (restart_core 1110, Flip 1128, await_health 1149, commit_upgrade 1168, roll_back 1199, upgrade_to 1222). The crate's vigie/ module owns none of the Vigie job handling. …
- **Verification**: upgrade/run.rs has 1324 non-test lines (test mod starts at 1325) mixing verb entry points (244-451), daemon quiesce (526), launchd templates/kickstart (693-756), the Vigie job lifecycle (769-992) and the apply/flip/rollback sequence (1110-1322); the file is not in the held list. The seams are real and private fns, so a pure-move split into vigie_job.rs/apply.rs is feasible, but it is a large mechanical diff with tests in the same file (~1400 lines of tests to re-point), so severity is low rather than medium.
- **Impact**: Five independent reasons to change (CLI verb surface, daemon quiesce, launchd templates, Vigie job, apply sequence) meet in one ~1300-line file; a change to how Vigie's plist is pointed or reloaded is reviewed and tested alongside the upgrade verb and the rollback path, and the Vigie job logic cannot be found from vigie/.
- **Refactor direction**: Split along the seams the file already has: upgrade/vigie_job.rs (pinned_vigie, vigie_plist, point_vigie_plist, reload/ensure/restore_vigie, vigie_seen/version), upgrade/apply.rs (ApplyDeps, Flip, templates/kickstart, restart_core, await_health, commit_upgrade, roll_back, upgrade_to), leaving run.rs as the verb entry points (resolve, upgrade, cancel_run, request_hand_off, rollback_run, record_apply). Pure moves; no behaviour change.
- **Severity & priority**: low (reported medium), priority 35, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-clarity-api-3

- **Category**: Code clarity
- **Pattern**: Misleading boolean name: `internal` means "show every harness notice"
- **Location**: crates/overlord/src/api/transcript.rs:297, 342, 366, 384 (drawn, transcript_before, transcript, internal param); crates/overlord/src/api/events.rs:138, 151, 327, 461 (join_read, frames_from, internal fields/params) vs events.rs:263 (EventsOptions.internal_notices)
- **Evidence**: One flag, from the workspace setting `chat.internal-notices` (routes/events.rs:136), is called `internal_notices` in EventsOptions and in config::panel::internal_notices, but `internal: bool` in about a dozen parameters and fields across transcript.rs and events.rs. It is finally passed to notice_shown(custom_type, internal). Without the doc lines, `transcript(session, after, internal)` reads as "an internal transcript" or "an internal caller".
- **Verification**: The same flag is `internal_notices` in EventsOptions (events.rs:263,495) but `internal` in transcript.rs:342,366,384 and events.rs:138,151,327,461. Pure parameter/field rename within non-off-limits files, no output change.
- **Impact**: Call sites such as `join_read(path, &cursor, internal)` don't say what the bool changes, and the same flag has two names one layer apart.
- **Refactor direction**: Use `internal_notices` (or `show_internal_notices`) everywhere the flag is threaded, matching EventsOptions and the setting.
- **Severity & priority**: low (reported low), priority 35, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-complex-api-4

- **Category**: Appropriate complexity
- **Pattern**: Failure state encoded in a positional tuple through nested matches
- **Location**: crates/overlord/src/cli/node.rs: spawn_verb (lines ~257-335)
- **Evidence**: `started` is `Result<(), (Error, bool, bool)>` built by a three-level nested `match rpc.place ... match rpc.home ... rpc.start().map_err(..)`, whose tuple fields (placed, never_started) are read back in `if let Err((e, placed, never_started))`, followed by a prompt-wait `loop` inside a `match` arm (nesting depth 5: match > Some arm > loop > if > return).
- **Verification**: cli/node.rs:272-285 encodes failure as `Err((Error, bool, bool))`, and the meaning of (placed, never_started) lives only in the comment at 268-271. Swapping the bools compiles and would wrongly retire a possibly-running session, so a named struct is a real, local improvement. The tuple is private to one function and documented, so severity is low. The change is mechanical and keeps behaviour. Not a BUG today.
- **Impact**: The meaning of the two bools exists only in a comment; swapping them compiles silently and would retire a session that may have started, or leave a placement behind.
- **Refactor direction**: Introduce a small struct/enum `StartFailure { error, placed, never_started }` (or `Placed`/`NotPlaced`) and extract `wait_ready_then_prompt(ctx, &rpc, session, node, text)` for the loop.
- **Severity & priority**: low (reported medium), priority 35, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-complex-daemon-1

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing abstraction levels
- **Location**: crates/overlord/src/ci_main/pass.rs ci_main (l.466-556)
- **Evidence**: 90 logic lines, ~11 branch points, 5 early returns, if-let chains. One body builds and sends the 'head has no check' notice text (l.478-500), saves state and returns Stale; then the release-cut path (l.503-516); then the restart-pending bookkeeping (l.520-528); then a 4-arm outcome match whose Flaky and Restart arms each log, mutate state and build a Restarted record inline (l.530-554). Every other step of the pass (tell_failed_release_jobs, already_cut_release, act_and_tell) is already a named helper, so these four blocks are the odd ones out.
- **Verification**: ci_main/pass.rs:466-556 holds the stale-notice text, release-cut path, restart-pending bookkeeping and a match with inline Flaky/Restart arms, while sibling steps (tell_failed_release_jobs, already_cut_release, act_and_tell) are helpers. File is not off-limits. Pure extraction is behaviour-preserving if log/save order is kept; no BUG.
- **Impact**: The pass's decision order (stale, failed release jobs, release cut, restart-pending, decide) is spread across inline blocks that each save state; a new decision needs edits in the middle of a 90-line body and each branch can only be tested through the whole pass.
- **Refactor direction**: Extract tell_stale(deps, commit, &mut state) -> Result<CiOutcome>, record_release_cut(...), mark_restart_pending(...) and restart_red_head(...) so ci_main reads as the ordered list of steps.
- **Severity & priority**: low (reported medium), priority 35, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-complex-daemon-2

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing selection and message composition
- **Location**: crates/overlord/src/supervisor/stagnation.rs check_held_reviews (l.959-~1035)
- **Evidence**: ~70 lines, 12 branch points, nesting 4. It first collects each working reviewer's first-held request under the db lock (two nested loops, l.968-982), then loops over them applying two thresholds, computes the push kind, and builds subject, line and a 10-line prose body inline (l.1000-1020) before Episode/Tell construction and notify_main.
- **Verification**: supervisor/stagnation.rs:959-1030: the db-locked first-held collection (two loops) and the ~10-line notice prose are inline in the gating loop; confirmed present. Not off-limits. Extracting held_first_requests and a pure notice builder is behaviour-preserving (lock scope must stay inside the block); medium overstated for a readability refactor.
- **Impact**: The data selection, the threshold decision and the notice wording cannot be tested apart; the wording change requires editing the loop that decides who is told.
- **Refactor direction**: Extract held_first_requests(deps) -> Result<Vec<(ReviewRequest,String,f64)>> and a pure held_review_notice(what, reviewer, since, now, thresholds) -> (subject, line, body); the loop keeps only the gating and notify_main.
- **Severity & priority**: low (reported medium), priority 35, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-complex-node-2

- **Category**: Appropriate complexity
- **Pattern**: Long dispatch function with nested handling inlined in match arms
- **Location**: crates/overlord/src/browser/mux.rs: Mux::response (lines 552-657)
- **Evidence**: ~106 lines, 8-arm `match pending`; the ConnBrowser and ViewerAttach arms each carry let-else, nested let-else/match and 3-5 pushed requests inline (nesting reaches 4: match > arm > match/let-else > pushes; lines ~590-640). Only Ignore/Version/ViewerCast are one-liners. Comment at ~621 explains focus emulation inline inside the arm.
- **Verification**: browser/mux.rs:552-657 Mux::response is ~106 lines; ConnBrowser (l.~574-597) and ViewerAttach (l.~598-632) arms carry nested let-else/match and inline pushes. Round 4 listed this function as 'partly fixed' (scan-round-4.md:63) without a stated decline reason, so it is still present. Extracting one method per arm keeps request order and outputs identical. Not a BUG.
- **Impact**: The arm bodies are individually testable units (attach a connection's browser session; attach a viewer) but are reachable only through the whole response dispatcher; adding a Pending variant grows an already 100-line function.
- **Refactor direction**: One method per non-trivial arm (`conn_browser_attached`, `viewer_attached`, `discovery_attached`), response reduced to the match that calls them.
- **Severity & priority**: low (reported medium), priority 35, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-design-api-1

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): audit-row target 'the body's text field X' hand-written in four route modules
- **Location**: crates/overlord/src/api/routes/github.rs repo_of (l.45-50); api/routes/mcp_auth.rs server_of (l.153-158); api/routes/mcp_servers.rs name_of (l.27-32); api/routes/plugins.rs body_text/source_of/id_of (l.79-92)
- **Evidence**: Each function is the same body `serde_json::from_slice::<Value>(body).ok().and_then(|body| body.get("<field>")?.as_str().map(str::to_owned)).unwrap_or_default()`, differing only by the field literal (repo, server, name, source, id). plugins.rs already holds the generic form body_text(body, field), but it is private, so the other three modules re-type it. They are all handed to Target::Body (api/http.rs:248-259) in audited(...) calls (github.rs:122, mcp_auth.rs:28,30, mcp_servers.rs:21-23, plugins.rs:60,71). Target already has by-name variants for path params (Param) and query params (Query), but none for a body field.
- **Verification**: Identical body-field extractors exist at github.rs:45, mcp_auth.rs:153, mcp_servers.rs:27 and plugins.rs:79 (body_text, plus source_of/id_of wrappers); all feed Target::Body (gate.rs:343). None of the files is off-limits. A Target::BodyField(&'static str) variant resolved in gate.rs keeps audit rows identical; impact is modest duplication, so medium is overstated.
- **Impact**: One audit-target rule, five copies. A change to how a body field becomes an audit target, such as trimming or bounding its length or handling a non-string value, has to be made in four files, and a copy that is missed records a different target for the same kind of input.
- **Refactor direction**: Add `Target::BodyField(&'static str)` next to Param/Query in api/http.rs, resolved in gate.rs alongside Target::Body using body_text's logic. Replace Target::Body(repo_of|server_of|name_of|source_of|id_of) with Target::BodyField("repo"|...) and delete the five helpers. Target::Body stays for computed targets (mcp tool_of, skills names_of, terminals, verb). Audit rows are unchanged.
- **Severity & priority**: low (reported medium), priority 35, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-design-node-2

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): vault/scan.rs re-implements RealExec's 'git runs as the code user' isolation rule by hand
- **Location**: crates/overlord/src/vault/scan.rs:128-152 git
- **Evidence**: scan.rs git() reads std::env::var(CODE_GIT_VAR) and, when set, spawns `<exe> __code-git` else `git`, with its own comment 'its git runs as the code user (RealExec's rule)'. The same rule lives in overlord-core/src/exec.rs:281-296 RealExec::command (program == "git" -> CODE_GIT_VAR -> __code-git). The copies already drift: RealExec reads the variable from its base Env and clears the child environment (env_clear + envs), scan.rs reads the daemon's process environment and passes it through unfiltered, and gets none of RealExec's timeout/group handling.
- **Verification**: vault/scan.rs:129-152 re-implements RealExec's CODE_GIT_VAR -> `__code-git` rule (overlord-core/src/exec.rs:281-296) from the process environment, without env_clear/timeout. The route (api/routes/vault.rs:218) calls scan() with no exec handle, so the rule is duplicated, but it is not a live bug today. Routing through Exec would change child env (env_clear) and timeouts, so it is not strictly behaviour-preserving; downgrade to low.
- **Impact**: A security invariant (overlordd's own git never runs as overlordd's user under session isolation) is enforced in two places; a change to the rule (another variable, another verb, an env filter) applied to RealExec silently misses the secret scan's git calls, which run in session checkouts.
- **Refactor direction**: Give scan() an &dyn Exec (the route already holds the daemon's exec) and run its git calls as Call::new(["git", "--no-pager", "-C", cwd, ...]) through Exec::run_async, deleting the hand-built Command and the CODE_GIT_VAR lookup.
- **Severity & priority**: low (reported medium), priority 35, confidence 0.8, fixable safely: no
- **Status**: open

### r5-design-orch-2

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): ticket (subjects) queries still written as raw SQL in swarm/merge beside the store::tickets accessors (r4-design-orch-6 residue)
- **Location**: crates/overlord/src/swarm/dispatch.rs L95-110 (SELECT 1 FROM subjects); crates/overlord/src/swarm/start.rs set_pending L53-59, mark_started L62-66, pending L88-99; crates/overlord/src/merge/push_grants.rs ticket_line L369-376; crates/overlord/src/swarm/alerts.rs L667-685
- **Evidence**: store/tickets.rs owns the subjects table's reads (ticket_id_of, ticket_session_of, record_of, open_of_session, newest_open_with_prefix, ...). Still outside it: dispatch.rs checks slug existence with its own `SELECT 1 AS one FROM subjects WHERE workspace=? AND slug=?`; start.rs reads and writes subjects.pending_brief/started_ts with raw UPDATE/SELECT; push_grants.rs ticket_line picks the session's newest open ticket with `SELECT slug FROM subjects WHERE workspace=?1 AND session=?2 AND closed_ts IS NULL ORDER BY created_ts DESC LIMIT 1` (the shape store::tickets::newest_open_with_prefix uses, and the opposite order of open_of_session's FIFO head); alerts.rs reads `SELECT slug, title, session FROM subjects` directly. Round 4 recorded this as partly fixed; these files are not off-limits now.
- **Verification**: Raw subjects SQL is still present at swarm/dispatch.rs:100, swarm/start.rs:55,65,92, merge/push_grants.rs:371 and swarm/alerts.rs:669; round 4 only marked r4-design-orch-6 'partly fixed'. push_grants.rs:371 does pick the newest open ticket (ORDER BY created_ts DESC) while store/tickets.rs:510 open_of_session treats the oldest as head, a latent inconsistency (possible BUG) but changing it alters behaviour; a safe fix moves the existing SQL verbatim into store::tickets accessors without changing order.
- **Impact**: A change to the ticket schema or to the 'which open ticket is a session's' rule must be found by grepping SQL strings across swarm/ and merge/; push_grants already picks the newest open ticket while the rest of the system treats the oldest (FIFO head) as the session's current one, so its ticket line can land on a different ticket than the one the session is working.
- **Refactor direction**: Add store::tickets accessors (exists, pending_brief get/set, mark_started's UPDATE, newest_open_of_session or reuse open_of_session's head, slug/title/session listing) and call them from dispatch, start, push_grants and alerts.
- **Severity & priority**: low (reported low), priority 35, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-design-rustlib-1

- **Category**: Design principle adherence
- **Pattern**: Speculative generality (YAGNI): one-variant enum CallEnv wrapping a plain map
- **Location**: crates/overlord-core/src/exec.rs :: enum CallEnv (l.88-92), Call::env (l.105), Call::new (l.127), Call::env_add (l.155-159), RealExec::environ (l.262)
- **Evidence**: `pub enum CallEnv { Add(BTreeMap<String, String>) }` has exactly one variant (rg 'CallEnv' finds no other variant anywhere in crates/). Every reader must destructure it with an irrefutable `let CallEnv::Add(vars) = &call.env;`: exec.rs:157 and :262 in the slice, plus about 25 copies in consumers and tests (e.g. overlord/src/doctor/fix.rs:882, merge/gh.rs:884, upgrade/release.rs:697, model/mod.rs:251, skill_sources.rs:399).
- **Verification**: CallEnv in crates/overlord-core/src/exec.rs:90 has the single variant Add; every reader uses an irrefutable destructure (exec.rs:157, :262, and ~25 consumers/tests such as doctor/fix.rs:882, merge/gh.rs:884, upgrade/release.rs:697). Replacing the field with the BTreeMap is behaviour-preserving; none of the touched files appear in the off-limits list. Mechanical but touches many files, so impact is small.
- **Impact**: Every caller that reads a call's added environment has to go through a wrapper that adds no information, and the doc comment ('the runner's base plus these') already says what the field holds. A reader may assume other env modes exist (replace or clear) and go looking for them. Every new test that checks GH_TOKEN repeats the destructuring line.
- **Refactor direction**: Replace the enum with the map itself: `pub env: BTreeMap<String, String>` (or a newtype struct if a name is wanted). Drop the `let CallEnv::Add(..) =` lines at every reader. Add a mode enum only once a second mode exists.
- **Severity & priority**: low (reported low), priority 35, confidence 0.95, fixable safely: yes
- **Status**: open

### r5-design-web-1

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): full date-time formatting bypasses the shared formatter
- **Location**: web/src/features/chat/Message.tsx said (l.53-63, `when.toLocaleString(LOCALE)` l.60) and l.101 (`new Date(at).toLocaleString(LOCALE)`); shared helper packages/core/src/time.ts fullDateTime (l.7-22)
- **Evidence**: packages/core/src/time.ts:16-22 documents fullDateTime as the instant 'as `toLocaleString(LOCALE)` writes it ... from one formatter built once rather than one per call'. Message.tsx still calls `toLocaleString(LOCALE)` directly twice (l.60 for the hover title, l.101 for the who/when line), building a formatter per call per message, while MemoryPage.tsx:96 and PartHistory.tsx:91 use fullDateTime for the same 'full date and time on hover' purpose.
- **Verification**: web/src/features/chat/Message.tsx:60 and :101 still call toLocaleString(LOCALE) while packages/core/src/time.ts:16-22 fullDateTime is documented as producing the same string from a single shared formatter. File is not off-limits. Swapping to fullDateTime(...) yields identical output (explicit default fields) and avoids per-call Intl construction.
- **Impact**: Two spellings of one format: a change to fullDateTime's fields (it spells out toLocaleString's defaults explicitly) no longer reaches chat messages, so hover titles can drift between chat and the other panels; each transcript render also builds a new Intl formatter per message.
- **Refactor direction**: Replace both `toLocaleString(LOCALE)` calls in Message.tsx with `fullDateTime(at)` from @overlord/core/time.
- **Severity & priority**: low (reported low), priority 35, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-state-api-1

- **Category**: State management
- **Pattern**: Duplicated mutable source of truth: Entry.pid shadows ChildRef.pid
- **Location**: crates/overlord/src/rpc/supervisor/mod.rs: Entry.pid (l.270) beside Entry.child: Option<ChildRef> whose ChildRef.pid (l.238); writers rpc/supervisor/child.rs register_child (l.515-522) and exited (l.1204-1206); readers mod.rs notify (l.1217), foreground (l.1558), answer (l.1278), live_agents (l.847)
- **Evidence**: The running child's pid is held twice: ChildRef.pid inside Entry.child and a separate Entry.pid. The only writers set them together (child.rs:515 `entry.child = Some(ChildRef { pid, .. })` then l.522 `entry.pid = Some(pid)`) and clear them together (l.1204 `entry.child = None`, l.1206 `entry.pid = None`). Readers do not trust the pair: notify and foreground read `e.pid.filter(|_| e.child.is_some())`, the ask answer filters `e.child.is_some() && e.pid == Some(pid)`, live_agents filters on child then maps `e.pid`; other readers (child.rs:847, 1069, 1128; mod.rs:795, 1156, 1319, 1499) read Entry.pid alone.
- **Verification**: Entry.pid (mod.rs:270) duplicates ChildRef.pid (mod.rs:238); the only writers are child.rs:522 (set) and child.rs:1206 (clear) next to the child set/clear, and readers guard inconsistently (mod.rs:1217, 1278, 1558 filter on child.is_some(); mod.rs:795, 1156, 1319, 1499 and child.rs:847, 1069, 1128 read pid alone). Not a current BUG; a pid() accessor derived from child is a mechanical fix. Care: the unguarded readers would change only if pid and child ever diverged (they do not today), and the exited path must clear child at the same point to keep behaviour identical.
- **Impact**: Two fields every writer must keep in lockstep across a 30-field struct; a future path that sets or clears one but not the other makes the guarded and unguarded readers disagree (a signal or IRC notice to a stale pid). The defensive `.filter(child.is_some())` copies show the invariant is already not obvious to readers.
- **Refactor direction**: Drop Entry.pid; derive it with a `fn pid(&self) -> Option<u32> { self.child.as_ref().map(|c| c.pid) }` accessor and use it at every reader (persist and status included), removing the `.filter(|_| e.child.is_some())` guards.
- **Severity & priority**: low (reported low), priority 35, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-arch-api-1

- **Category**: Architecture coherence
- **Pattern**: Circular dependency: isolation composes rpc::supervisor's process backends while rpc::supervisor depends on isolation
- **Location**: crates/overlord/src/isolation/mod.rs: hosting_parts (l.101-119); counterpart rpc/supervisor/mod.rs:154 (crate::isolation::SessionUsers), rpc/supervisor/process.rs:147 (crate::isolation::client::SpawnerClient), rpc/supervisor/tmpdir.rs:21 (crate::isolation::encoded); sole caller rpc/hosting.rs:97
- **Evidence**: isolation/mod.rs documents SessionUsers as 'What the session host asks of isolation' (the session host consumes isolation), and rpc::supervisor imports isolation's SessionUsers, SpawnerClient and encoded. Yet isolation::hosting_parts returns Arc<dyn crate::rpc::supervisor::process::Processes> and constructs crate::rpc::supervisor::process::SpawnerProcesses / OsProcesses itself, so isolation also depends on the supervisor's internals. Its only caller is rpc/hosting.rs:97, which already assembles the supervisor.
- **Verification**: isolation/mod.rs:101-119 hosting_parts builds rpc::supervisor::process::{SpawnerProcesses,OsProcesses} while rpc/supervisor imports isolation::{SessionUsers,client::SpawnerClient,encoded}, so the module dependency is cyclic; its only caller is rpc/hosting.rs:97. Moving the function to rpc/hosting.rs is a pure relocation (keep the cfg(linux) split and daemon_isolation call), none of the files are off-limits.
- **Impact**: isolation and rpc::supervisor depend on each other: a change to the supervisor's Processes trait or its backend structs forces an edit in the isolation module, and isolation cannot be read or reused without the rpc layer. The composition decision (which Processes backend to use) lives away from the composition root that consumes it.
- **Refactor direction**: Move hosting_parts into rpc/hosting.rs (its only caller) and have isolation expose only daemon_isolation()/its Isolation (client + SessionUsers); the dependency then runs one way, rpc -> isolation.
- **Severity & priority**: low (reported low), priority 30, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-arch-orch-1

- **Category**: Architecture coherence
- **Pattern**: Compatibility re-export shim left by a move: three import paths for one type (remaining part of r4-arch-orch-7)
- **Location**: crates/overlord/src/rpc/backend.rs:21 (pub use crate::future::BoxFuture); crates/overlord/src/rpc/mod.rs:6 (pub use backend::{..., BoxFuture, ...}); importers in slice: merge/pass.rs, swarm/waits.rs
- **Evidence**: Round 4 moved BoxFuture to crate::future (future.rs:8) but kept two re-exports. Today 22 files import crate::future::BoxFuture, 29 non-test files still import it as crate::rpc::backend::BoxFuture (e.g. merge/pass.rs, swarm/waits.rs, daemon/boot.rs, ci_main/pass.rs, notice.rs), and model/mod.rs:17 and watcher/call.rs:22 (plus 7 test files) import crate::rpc::BoxFuture. Of the rpc::backend importers only node/follow.rs, node/uplink.rs, rpc/remote/fake_node.rs and session_host.rs are held (#194 and others); the rest are free.
- **Verification**: rpc/backend.rs:21 still `pub use crate::future::BoxFuture` and rpc/mod.rs:6 re-exports it; about 30 non-test files (ci_main/pass.rs, daemon/boot.rs, merge/pass.rs, swarm/waits.rs, mesh.rs, model/mod.rs...) still import it via rpc::backend or rpc::, matching scan-round-4 'partly fixed' status. Pure import re-pointing, no behaviour change. The re-exports themselves cannot be dropped yet because held files (node/follow.rs, node/uplink.rs, rpc/remote/fake_node.rs, session_host.rs) still use them, so only the free importers can be fixed now.
- **Impact**: Daemon passes and hooks with no RPC role still depend on the rpc module for a generic type, and one type is spelled three ways, so a reader or a grep for its users must check three paths; the r4 fix is left half done.
- **Refactor direction**: Re-point every free importer to crate::future::BoxFuture, drop the BoxFuture item from rpc/mod.rs:6 and the pub use at rpc/backend.rs:21 (keeping a private `use crate::future::BoxFuture` in backend.rs) once the held files are free; the held importers follow with their PRs.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-api-2

- **Category**: Code clarity
- **Pattern**: Misleading name and magic numbers: rate-limit buckets named by key type, with unnamed rates
- **Location**: crates/overlord/src/api/session_auth.rs:19-36 (struct WebGuards, impl Default); uses at crates/overlord/src/api/routes/auth.rs:148, 413, 420, 477
- **Evidence**: WebGuards has four undocumented fields: action, ip, login, login_global. `ip` is only the passkey login-finish bucket (auth.rs:477, key `ip:{addr}`). `login` is the login-options bucket, also per address (auth.rs:413, key `login:{addr}`). `action` also holds per-address `ip:{addr}` keys (auth.rs:148, session_auth.rs:181). The rates are bare literals: Limiter::new(60.0, 1.0), (10.0, 1.0 / 6.0), (5.0, 1.0 / 12.0), (120.0, 1.0). The comment at auth.rs:405-407 ("its five attempts") restates one of them.
- **Verification**: session_auth.rs:19-36 has undocumented fields action/ip/login/login_global with bare literal rates; `ip` is the login-finish bucket keyed `ip:{addr}` (auth.rs:476) and `action` also takes `ip:{ip}` keys (auth.rs:148). Renaming fields and naming rate consts is behaviour-preserving, confined to session_auth.rs and auth.rs.
- **Impact**: A guard named `ip` is not the per-address guard, since three buckets are keyed by address. Changing a login rate means matching an unnamed literal against a comment in another file.
- **Refactor direction**: Rename the fields by the step they guard (e.g. `login_finish`, `login_options`, `login_options_all`, `mutation`), give each a one-line doc, and name the capacity and refill rates as constants next to WebGuards.
- **Severity & priority**: low (reported low), priority 30, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-clarity-api-4

- **Category**: Code clarity
- **Pattern**: Magic number and duplicated literal in a user-facing limit message
- **Location**: crates/overlord/src/api/gate.rs:233-245 (BodyCap::plugin_storage)
- **Evidence**: The limit is `QUOTA_BYTES + 8 * 1024`, and the 8 KiB frame allowance has no name. The message writes the quota twice: once as `{QUOTA_BYTES}` and once as a hardcoded "(1 MiB)". The sibling caps (icon at 247-256, upload at 259-268) compute their KiB/MiB figure from the constant.
- **Verification**: gate.rs:233-245 uses unnamed `8 * 1024` and hardcodes "(1 MiB)" while QUOTA_BYTES (storage.rs:11) is 1024*1024; icon()/upload() derive their figures. Computing MiB from QUOTA_BYTES yields identical text today and adds a named const.
- **Impact**: If plugins::storage::QUOTA_BYTES changes, the refusal still tells the plugin "1 MiB". The frame allowance can't be found or reused by name.
- **Refactor direction**: Add `const STORAGE_FRAME_MAX: usize = 8 * 1024` and write the MiB figure as `QUOTA_BYTES / (1024 * 1024)`, as upload() does.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-daemon-1

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology / duplicated concept: two named helpers plus inline joins for the one mcp.json path
- **Location**: crates/overlord/src/mcp.rs:13 (mcp_config_path); crates/overlord/src/mcp_auth/config.rs:59 (mcp_config_file); crates/overlord/src/mcp_servers.rs:111 (entries); crates/overlord/src/omp.rs:356 (rewrite under lock)
- **Evidence**: mcp.rs:13 `pub fn mcp_config_path(env) -> agent_dir(env).join("mcp.json")`; mcp_auth/config.rs:59 `pub fn mcp_config_file(agent_dir) -> agent_dir.join("mcp.json")` (used by api/routes/mcp_auth.rs:176 as `mcp_config_file(&agent_dir(env))`, i.e. exactly mcp_config_path); mcp_servers.rs:111 and omp.rs:356 each spell `agent.join("mcp.json")` again. hindsight/bank.rs:22 imports the first name, mcp_auth/probe.rs:21 the second.
- **Verification**: mcp.rs:13 mcp_config_path(env) and mcp_auth/config.rs:59 mcp_config_file(agent_dir) both build agent_dir/mcp.json (api/routes/mcp_auth.rs:176 and probe.rs:105 call the latter with agent_dir(env)); mcp_servers.rs:111, omp.rs:356, isolation/session.rs:512 and session_access.rs:513 re-spell the literal. Pure naming duplication, no behaviour bug; unifying onto one function is behaviour-preserving.
- **Impact**: One file reached under two function names (`_path` vs `_file`) and two bare literals; a reader cannot tell they are the same file without reading each, and a rename/relocation of mcp.json must find four sites.
- **Refactor direction**: Keep one function (e.g. mcp::mcp_config_path taking the agent dir, with an env wrapper if needed) and route mcp_auth, mcp_servers::entries and omp's rewrite through it; delete mcp_config_file.
- **Severity & priority**: low (reported low), priority 30, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-clarity-daemon-2

- **Category**: Code clarity
- **Pattern**: Magic strings: the lavish-axi package name repeated as a literal beside its named constant
- **Location**: crates/overlord/src/lavish/runtime.rs:285 (pinned_version); crates/overlord/src/lavish/tools.rs:75; crates/overlord/src/doctor/fix.rs:103; crates/overlord/src/lavish/adapter.rs:18 (APP)
- **Evidence**: lavish/adapter.rs:18 defines `pub const APP: &str = "lavish-axi"`, yet runtime.rs:285 `tool_pins::get(Kind::Npm, "lavish-axi")`, tools.rs:75 `tool_pins::get(Kind::Npm, "lavish-axi")` and doctor/fix.rs:103 `(pin.name == "lavish-axi")` repeat the literal (plus tests in tool_pins.rs, adapter.rs:496, tools.rs:172, doctor/fix.rs:802/841/867).
- **Verification**: adapter.rs:18 defines APP = "lavish-axi" while runtime.rs:285, tools.rs:75 and doctor/fix.rs:103 repeat the literal (doctor/fix.rs has LAVISH_PACKAGE nearby). A typo would yield None silently; replacing production literals with a shared constant is trivial and safe.
- **Impact**: The pin-row key, the /health app identity and the doctor's fix selector are the same name spelled separately; a typo in one silently yields `None` from tool_pins::get (runtime.rs falls back to an empty version) instead of a compile error.
- **Refactor direction**: Use lavish::adapter::APP (or a LAVISH_PIN constant next to LAVISH_PACKAGE in tool_pins.rs) at every lookup site.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-node-1

- **Category**: Code clarity
- **Pattern**: Magic boolean selects HTTP verb
- **Location**: crates/overlord/src/github_app/mod.rs: App::call (line 335), callers lines 249, 287, 319
- **Evidence**: `call(&self, post: bool, path, body)`; callers pass bare `true, format!(...)` and `false, path.clone(), None`; the bool is turned into "POST"/"GET" at line 358 and into GithubRequest.post.
- **Verification**: github_app/mod.rs:335 `call(&self, post: bool, ...)` with callers at 249, 287 (true) and 319 (`call(false, ..)`); bool becomes "POST"/"GET" at 358 and GithubRequest.post at 342. A private method enum or get/post split is behaviour-preserving.
- **Impact**: Call sites read as call(true, ...) with no hint of meaning; swapping with body presence is easy to get wrong.
- **Refactor direction**: Pass a method enum (or split into get/post helpers) instead of a bool.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-node-2

- **Category**: Code clarity
- **Pattern**: Magic boolean direction flag
- **Location**: crates/overlord/src/upgrade/run.rs: restart_core (1110) -> core_job::reload (core_job.rs:91-100)
- **Evidence**: `restart_core(f, deps, forward)` called as `restart_core(f, deps, false)` (1203) and `(…, true)` (1307); reload picks plist.after/plist.before by `forward`.
- **Verification**: upgrade/run.rs:1110 restart_core takes `forward: bool`, called at 1203 (false) and 1307 (true); core_job.rs:100 only uses it to choose plist.after/before. Replacing with a Forward/Rollback enum is local and behaviour-preserving.
- **Impact**: Rollback vs forward is unreadable at call sites.
- **Refactor direction**: Pass the plist text/enum (Forward|Rollback) chosen by the caller.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-orch-3

- **Category**: Code clarity
- **Pattern**: Near-identical names for different operations
- **Location**: crates/overlord/src/merge/train/lifecycle.rs:20 ensure_train_of_slot vs :73 ensure_train_for_slot
- **Evidence**: ensure_train_for_slot is only `db.tx(|_| ensure_train_of_slot(..))` (lifecycle.rs:73-75); the two names differ by one preposition and the only difference (own transaction vs caller's transaction) is in the doc comment. Callers: carried.rs:51,484 use `_of_slot` (inside a transaction), cli/merge.rs:1194 uses `_for_slot`.
- **Verification**: merge/train/lifecycle.rs:20 ensure_train_of_slot (caller's tx) and :73 ensure_train_for_slot (own db.tx) differ by one preposition; callers carried.rs:51,484 and cli/merge.rs:1194 confirm. A pure rename (e.g. _in_tx suffix) is behaviour-preserving and not off-limits.
- **Impact**: Picking the wrong one by autocomplete either nests a transaction or writes without one; the name gives no hint.
- **Refactor direction**: Rename so the transaction scope is in the name, e.g. ensure_train_of_slot_in_tx and ensure_train_of_slot.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-rustlib-2

- **Category**: Code clarity
- **Pattern**: Repeated magic strings for event kinds
- **Location**: crates/overlord-core/src/ticket_history.rs:282 (merge_event_entry) and :308 (slot_event_entry), slot_text match arms
- **Evidence**: `"merged" | "merged-outside" | "merged-in-train"` appears twice in ticket_history.rs, and slot_text matches bare literals ("ordered", "called", "cancelled", "ci-red", ...). The same names are defined as constants in crates/overlord/src/merge/slots/rows.rs:391-400 (`event_kind::MERGED`, `MERGED_OUTSIDE`, `MERGED_IN_TRAIN`, ...), whose doc says 'their readers match the same names'; queries.rs:310/314 repeat the list again as SQL text.
- **Verification**: ticket_history.rs:282 and :308 repeat the merged-kind literals and slot_text (:330-340) matches bare literals, while rows.rs:391 defines event_kind constants (plus SQL text in queries.rs); overlord-core cannot see overlord's constants, so no compiler link. Not a current bug. Fix needs moving constants into overlord-core and re-pointing rows.rs; feasible but wider.
- **Impact**: A renamed or added merge event kind must be updated in three places in two crates with no compiler link; a miss silently drops the event from the ticket history (match falls to `_ => return None`).
- **Refactor direction**: Move the `event_kind` constants (and a `MERGED_KINDS` slice) into overlord-core (e.g. ticket_history or a merge module), use them in ticket_history.rs and re-export/use them from merge/slots/rows.rs.
- **Severity & priority**: low (reported low), priority 30, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-api-6

- **Category**: Appropriate complexity
- **Pattern**: Central middleware with one large match whose Child and Session arms carry full audit/cookie logic
- **Location**: crates/overlord/src/api/gate.rs: gate (lines ~54-135)
- **Evidence**: ~85 lines; Principal::Child arm builds an audit-entry closure, branches on allowed, audits refusal, runs next, then re-audits with the status; Principal::Session arm computes the mutation guard and re-appends set-cookies; path special cases (openapi, auth, vigie) precede. Three audit() call shapes and two Request::from_parts rebuilds inline.
- **Verification**: gate.rs:59-140 is one match whose Child arm (l.90-119) builds the audit closure, audits the refusal, runs next and re-audits with the status, and whose Session arm (l.120-140) computes the mutation guard and re-appends cookies; the path pre-checks precede it. Evidence holds (about 80 lines, not 85; the Bearer/User and allowed-Child arms already use forward). Extracting gate_child/gate_session is mechanical and behaviour-preserving; it is a refactor, not a BUG.
- **Impact**: Adding a principal kind or changing the audit rule means editing the one function every API request passes through.
- **Refactor direction**: Move each arm into `gate_child(deps, call, parts, body, next, session)` and `gate_session(...)` next to `forward`, leaving gate() as path pre-checks plus the principal dispatch.
- **Severity & priority**: low (reported low), priority 30, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-daemon-3

- **Category**: Appropriate complexity
- **Pattern**: Long function with four-arm select loop
- **Location**: crates/overlord/src/processes/runner.rs run_command (l.291-368)
- **Evidence**: 78 lines, 14 branch points, nesting 5, three exits that each build the (code, output) pair differently (spawn failure 127, deadline in the select loop, deadline during drain). It spawns the child, wires two reader tasks, builds intervals, runs a tokio::select! with the deadline, a progress callback, a cancel poll and an abort future (each arm re-checks the Option already tested in its `if` guard: `if opts.on_update.is_some()` then `if let Some(update) = opts.on_update`), then performs the drain-with-grace.
- **Verification**: processes/runner.rs:291-368: run_command spawns, wires readers, and runs a select with arms guarded by `if opts.on_update.is_some()` then re-checking `if let Some(update) = opts.on_update` (l.~330-340), and the same for cancelled; three exits build (code, output) differently. Real but modest; extraction must preserve kill/drain order. No BUG.
- **Impact**: Deadline kill, abort, cancel and progress-report behavior are only reachable through spawning real shell processes; the duplicated Option guards invite the guard and the body drifting apart.
- **Refactor direction**: Split into spawn_with_tails(params) -> Result<(Child, Tail, Tail, readers)>, wait_for_exit(child, opts, deadline) -> Result<ExitStatus-or-Deadline>, and drain_readers(readers, deadline); give optional arms a pending-future when absent instead of guard plus re-check.
- **Severity & priority**: low (reported medium), priority 30, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-complex-daemon-4

- **Category**: Appropriate complexity
- **Pattern**: Long function assembling a view with counter-mutating closure
- **Location**: crates/overlord/src/processes/pass.rs view_of (l.523-603)
- **Evidence**: 81 lines. Builds the admitted-id set, merges running and admitted, sorts, maps running entries, then a filter_map closure that mutates an outer `waiting_seen` counter to number waiting entries (l.553-568), maps services, then computes pool axes with a nested closure `axis` over seven fields.
- **Verification**: processes/pass.rs:523-603: view_of uses an outer `waiting_seen` counter mutated inside a filter_map (l.~553-568) and a nested `axis` closure over seven fields; confirmed. Replacing with filter().enumerate() (position = idx+1) preserves numbering; helper extraction is safe. No BUG.
- **Impact**: Queue-position numbering depends on a side-effecting closure inside an iterator adapter; the three entry groups (running, waiting, services) and the axis math can only be checked through the whole ProcessesView.
- **Refactor direction**: Extract running_entries, waiting_entries (enumerate on the filtered iterator, no outer counter), service_entries and pool_axes(pool, capacity_known) -> (Axis cpu, Axis ram).
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-complex-daemon-5

- **Category**: Appropriate complexity
- **Pattern**: Long function with sequential start phases
- **Location**: crates/overlord/src/lavish/runtime.rs ensure (l.361-~445)
- **Evidence**: 84 logic lines, nested blocks for stop-gate, backoff check, tool resolution on spawn_blocking, stale reaping, spawn, readiness select with a (String,bool) error tuple, live-state publication, status write and watch_exit spawn. The `(why, alive)` bool tuple threads whether to kill from the select into the error arm.
- **Verification**: lavish/runtime.rs:361-445: ensure is a long ordered async fn with the (String,bool) tuple from the ready-or-exited select threading kill-or-not into the error arm; confirmed (a comment already documents the flag). Not off-limits (lavish/runtime.rs is not in the held list, unlike lavish/mod.rs). A StartFailure struct and helper split is behaviour-preserving if lock/await order is kept.
- **Impact**: A start-up step added or reordered must be placed inside one long async fn; the ready-or-exited select is only testable with the whole spawner.
- **Refactor direction**: Extract refuse_if_backing_off(&Live,now), resolve_tools(wanted), wait_ready_or_exit(...)-> Result<version, StartFailure{why, alive}> and publish_running(...); ensure becomes the ordered sequence.
- **Severity & priority**: low (reported low), priority 30, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-complex-node-1

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing abstraction levels (env assembly, isolation env rewrite, process spawn, stdin feed, timeout/TERM/KILL escalation, output drain, exit decode)
- **Location**: crates/overlord/src/vault/run.rs: pub async fn run (lines 337-440)
- **Evidence**: ~104 lines, ~12 decision points (if/if let/match, nested if-let-else inside the timeout block, a for loop inside `if let Some(run_as)`), one function does: hold values in the cleaner, cwd check, env_of, write_files, build the base env minus vault names, rewrite HOME/USER/TMPDIR/XDG vars for run_as (lines ~358-376), start, spawn stdin writer, spawn capture tasks, timeout then TERM then KILL_GRACE then KILL, drain, decode exit status, clean output. The run_as env rewrite and the TERM/KILL escalation are self-contained blocks.
- **Verification**: vault/run.rs:337-440 is ~104 lines; the run_as env rewrite (l.358-376) and the base-env stripping are self-contained and extractable as a pure `command_env`. Not off-limits (only vault/route.rs is). Pure extraction is behaviour-preserving, but the function is a linear sequence, so impact is modest (low). Not a BUG.
- **Impact**: Hard to test the env construction and the kill escalation separately (only reachable through a real spawn); a change to one phase needs the whole function read.
- **Refactor direction**: Extract `command_env(base, run_as, env, paths) -> BTreeMap` and `wait_with_grace(&mut child, timeout) -> (status, timed_out)`; keep `run` as the sequence of those.
- **Severity & priority**: low (reported medium), priority 30, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-node-4

- **Category**: Appropriate complexity
- **Pattern**: Long async function with nested approval/sign-in decision tree and duplicated reuse check
- **Location**: crates/overlord/src/node/node_vault.rs: NodeVault::grant (lines 584-682)
- **Evidence**: ~99 lines, CC~18, 6 parameters counting self (provider, duration_s, reason, session, items). Seven early returns across grant_problem, reusable (checked twice, lines ~600 and ~626 with identical `VaultAnswer::Granted{grant: open, reused: true}` construction), account lookup, begin_approval, a 5-arm match on Approval each returning refused(..), and then `if let Some(shared) ... else { match stored {..None => match ask_password..} ; match sign_in_storing }` which nests 4 deep (if-else > let-match > match > match).
- **Verification**: node/node_vault.rs:584-682 grant is ~99 lines; the Approval->refusal 5-arm match (l.~632-648) is a pure mapping and the shared-vs-sign-in session block nests 4 deep. The reuse check appears twice (l.~594 and ~626), but the second is a deliberate recheck under the approval mark (comment l.625), so only the answer construction is duplicated. node_vault.rs is not off-limits (only node_vault/platform.rs and tests). Extraction preserves behaviour. Not a BUG.
- **Impact**: Approval policy (what refusals exist) and session acquisition (shared vs sign-in) are interleaved in one body; the Approval->refusal mapping is a pure function that cannot be tested without a platform.
- **Refactor direction**: Extract `approval_refusal(Approval) -> Result<Option<Secret>, VaultAnswer>` and `vault_session_for(provider, account, stored) -> Result<Arc<..>, Refusal>`; helper `reused(open)` for the duplicated answer.
- **Severity & priority**: low (reported medium), priority 30, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-complex-node-5

- **Category**: Appropriate complexity
- **Pattern**: Long function with computed nested tail and three tiers of derived state
- **Location**: crates/overlord/src/upgrade/advise.rs: advise_pass (lines 524-610)
- **Evidence**: ~86 lines, CC~18: reinject, settle, channel, release fetch, `auto` computation (db lock + string compare), act with AdviseFacts, tell_states (5 params), pin computation via PinState, `keep_source_pin` match with duplicated chain (`Store::new(&db,key).keep_source_pin(..)?.action.name()` in both arms differing only in the last argument), then a state label chosen by a 5-arm match with a guarded `None if installed.zip(release).is_some_and(..)` arm.
- **Verification**: upgrade/advise.rs:524-610 advise_pass has the duplicated `Store::new(&db,key).keep_source_pin(PIN_SOURCE, deps.now, ..)?.action.name()` chain in the two Want arms (l.~582-589), differing only in the last argument, and the state label match (l.~590-604) is a pure function of open/newer/installed/release. upgrade/advise.rs is not off-limits (only upgrade/queue.rs). Both extractions are behaviour-preserving. Not a BUG.
- **Impact**: The state label (requested/armed/available/current/unknown) is a pure function of (open, newer, installed, release) buried at the end of an IO function; the pin-keeping match duplicates its call.
- **Refactor direction**: Extract `advice_state(open, newer, installed, release) -> &'static str` and collapse the match to `let pin = match want { Want::Close => None, Want::Pin(p) => Some(p) }; Store::new(..).keep_source_pin(.., pin.as_ref())`.
- **Severity & priority**: low (reported low), priority 30, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-orch-2

- **Category**: Appropriate complexity
- **Pattern**: Long function with 7 parameters running three phases and a dynamic-SQL closure
- **Location**: crates/overlord/src/swarm/waits.rs: settle_group (lines 824-910)
- **Evidence**: ~85 lines, params (s,key,group,probes,ship,exec,out); phases: already-released re-notify, probe-and-stamp unheld rows (nested for > closure `set` building UPDATE strings from `assignments` text > if/else-if), then re-read all rows, release and notify. The release+notify tail (release_notice, stamp_set woken_ts, out.woken.push) is duplicated in the first and last phase.
- **Verification**: swarm/waits.rs:824-910 settle_group has 7 params, a string-assembled UPDATE closure `set`, and the release_notice + stamp_set(woken_ts) + out.woken.push tail appears twice (~843-848 and ~899-903). Extracting a shared notify helper is feasible without changing order or errors. Structure only, not a BUG.
- **Impact**: Duplicated wake sequence can drift between the retry path and the first-release path; the string-assembled UPDATE closure is not testable on its own.
- **Refactor direction**: Extract `stamp_held(db,key,row,assignment)` as a named fn with two variants (held/checked), and `wake(s,first,evidence,now,out)` used by both exits; bundle (s,key,probes,ship,exec) into a settle context.
- **Severity & priority**: low (reported medium), priority 30, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-complex-web-2

- **Category**: Appropriate complexity
- **Pattern**: Long component with many concerns and 13 hooks
- **Location**: web/src/features/chat/SessionChat.tsx: SessionChat (lines 41-285)
- **Evidence**: 244-line function; destructures 28 names out of useSessionChat; 13 hook calls; cite-channel registration effect (45-52), send counter (56-63), view memo, popover handle, main/task derivation, usePendingSummary, then a long JSX tree passing ~20 props to the composer.
- **Verification**: SessionChat.tsx:41-285 destructures about 28 names from useSessionChat and holds the cite-channel registration effect (about 74-84) next to a long JSX tree, as cited. The function is long and the effect is self-contained, so the extraction is easy and safe. Impact is readability only, so medium is overstated. Not a BUG.
- **Impact**: Wiring, cite registration and derived-state logic share one scope; the 28-field hook return is a data clump that every consumer re-destructures.
- **Refactor direction**: Move the cite-channel effect into `useCiteRegistration(session, citeChannel)` and the sends counter into the transcript/composer pair that uses it; split the JSX into a ChatBody and ChatComposerArea receiving grouped objects.
- **Severity & priority**: low (reported medium), priority 30, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-complex-web-6

- **Category**: Appropriate complexity
- **Pattern**: Component with six input handlers and mutable refs in one scope
- **Location**: web/src/features/browser/BrowserLiveView.tsx: BrowserScreen (lines 181-368)
- **Evidence**: 188-line function, ~28 decision points; onMouse (232-266) branches on kind ('mouseMoved' vs pressed/released) with a nested pressed.current check and shares `pressed`, `surface`, `focusOnHold` refs with onLeave, onKey, onPaste, onWheel and two effects.
- **Verification**: BrowserScreen (web/src/features/browser/BrowserLiveView.tsx:181-368) still holds onWheel, two effects, onMouse, onLeave, onKey and onPaste sharing the pressed/surface/focusOnHold refs; onMouse branches on kind with a nested pressed.current check (~line 232-266). Round 4 only partly fixed the same area (docs/quality/scan-round-4.md:625 says the remote-input hook was left), so it is not already fixed and the file is not off-limits. Extracting a pointer/key relay hook is a pure move, but it touches ref sharing and focusOnHold, and the test can only check frame order through DOM events. Not a BUG; a refactor.
- **Impact**: Mouse-state machine (pressed button tracking, release on leave) is spread across three closures and cannot be exercised without DOM events.
- **Refactor direction**: Extract `usePointerRelay(socket, picture, page, held)` returning {onMouse, onLeave, onWheel} and a `useKeyRelay` for key/paste; BrowserScreen keeps layout and states.
- **Severity & priority**: low (reported low), priority 30, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-dead-api-1

- **Category**: Dead code and unused artifacts
- **Pattern**: Production pub const reached only by tests (ungated)
- **Location**: crates/overlord/src/api/routes/plugin_v1.rs ImplicitPermission::ALL (l.51-55)
- **Evidence**: rg 'ImplicitPermission' over the whole repository finds ALL defined at plugin_v1.rs:51 and used only by the in-crate test crates/overlord/src/tests/plugins.rs:1245 (imported at :8). The six production uses (plugin_v1.rs:320, 1047, 1081, 1110, 1146, 1167) name single variants through ImplicitPermission::X.as_str() in utoipa extensions and never read ALL. The const is ungated `pub` in `pub mod routes` under `pub mod api` (lib.rs:8), so rustc's dead_code lint cannot flag it. This is the same shape as r4-dead-api-1 and r3-dead-api-2/3, which were fixed by #[cfg(test)].
- **Verification**: ImplicitPermission::ALL (plugin_v1.rs:51) is ungated pub and its only reader is the in-crate test tests/plugins.rs:1245; production uses call single variants. plugin_v1.rs is not off-limits. Adding #[cfg(test)] keeps the test compiling and leaves behaviour unchanged.
- **Impact**: It reads as a production list of the implicit permissions that something in the daemon enumerates, but only a consistency test does. The exhaustive list is also compiled into the release binary for no reader.
- **Refactor direction**: Gate ALL with #[cfg(test)] (the test in tests/plugins.rs is in-crate and keeps compiling), or move the array into that test. Behaviour is unchanged.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-dead-daemon-1

- **Category**: Dead code and unused artifacts
- **Pattern**: Production export used only by its own inline test (ungated test oracle)
- **Location**: crates/overlord/src/lavish/adapter.rs SDK_MESSAGES_USED (lines 27-36)
- **Evidence**: pub const SDK_MESSAGES_USED is compiled without #[cfg(test)]. rg -w SDK_MESSAGES_USED over the whole repository finds it only at its definition (adapter.rs:29) and in the inline test the_sdk_still_speaks_every_message_the_viewer_relies_on (adapter.rs:639); the other hits are in docs/plans/*.md. No production path reads the list: the adapter sends and hears no lavish: message by this constant, and the doc comment points at packages/core/src/artifacts/lavishProtocol.ts as the viewer's list. Because overlord is a lib with `pub mod lavish`, rustc's dead_code lint cannot flag it.
- **Verification**: SDK_MESSAGES_USED (crates/overlord/src/lavish/adapter.rs:29) is an ungated pub const whose only reader is the inline test at adapter.rs:639; rg finds no other use. The file is not in the off-limits list. Gating it #[cfg(test)] or moving it into mod tests is behaviour-preserving (same pattern as round 4 test-oracle gating).
- **Impact**: A pub constant looks like the adapter's authority on which lavish messages it speaks, but changing it changes only the test. Same shape as round 4's r4-dead-daemon-2 (test oracle left ungated), which was fixed by gating.
- **Refactor direction**: Put SDK_MESSAGES_USED behind #[cfg(test)] or move it into the adapter's mod tests; behaviour unchanged.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-dead-node-1

- **Category**: Dead code and unused artifacts
- **Pattern**: Unreferenced export (constant with no reader, not even in tests)
- **Location**: crates/overlord/src/upgrade/release.rs: POLL_SECONDS (l.29-35)
- **Evidence**: rg -n -w POLL_SECONDS crates/ finds only the definition at upgrade/release.rs:35; no production, test or doc-link reference. The release-poll period is actually read by upgrade/advise.rs:88-90 straight from crate::config::daemon::RELEASE_POLL_DEFAULT (via the upgrade.release-poll-seconds setting). Its sibling NO_RESULT_SECONDS in upgrade/advise.rs:55-61 was gated #[cfg(test)] in round 4 (r4-dead-node-5, fixed), but this one was missed and is not gated.
- **Verification**: rg -nw POLL_SECONDS crates finds only the definition at upgrade/release.rs:35; no readers anywhere, and release.rs is not off-limits. Deleting the constant with its doc comment and #[allow] block (l.29-35) is behaviour-preserving; the doc comment is the only thing tying it to the setting.
- **Impact**: The doc comment ('How old the cached newest release may grow before the advise pass asks GitHub again') names a constant the advise pass never reads, so a reader looking for the poll period lands on dead code instead of the setting; the clippy allow block it carries is noise.
- **Refactor direction**: Delete POLL_SECONDS and its #[allow] block; the setting's default lives in config::daemon::RELEASE_POLL_DEFAULT, which advise.rs already uses.
- **Severity & priority**: low (reported low), priority 30, confidence 0.95, fixable safely: yes
- **Status**: open

### r5-dead-rustlib-1

- **Category**: Dead code and unused artifacts
- **Pattern**: Unreferenced public function (and the import that exists only for it)
- **Location**: crates/overlord-core/src/json.rs: print_line (lines 19-23); `use std::io::Write as _;` (line 8)
- **Evidence**: `pub fn print_line(text: &str)` writes one line to a locked stdout and ignores a closed pipe. `rg -n 'print_line' crates/ web/src packages/` finds only this definition and an unrelated private `fn print_line(value: &Value)` in crates/overlord/src/cli/guard.rs:176, called at cli/guard.rs:231. Nothing imports `json::print_line`, including tests, and no glob import of `overlord_core::json::*` exists. `git log -S 'fn print_line' -- crates/overlord-core` shows only the initial snapshot. In json.rs, `writeln!`/`.flush()` appear only on line 22, so `use std::io::Write as _;` at line 8 is needed only by this dead function. rustc's dead_code lint cannot report it because overlord-core is a library and the function is pub.
- **Verification**: crates/overlord-core/src/json.rs:20 `pub fn print_line` has no callers anywhere (only a private, unrelated fn print_line in cli/guard.rs:176 taking &Value). `use std::io::Write as _` (line 8) is used only by the writeln!/flush on line 22; the other write! calls (45, 327) use fmt::Write. json.rs is not off-limits. Deleting the function and the import is behaviour-preserving.
- **Impact**: A reader looking for the crate's 'print a line safely' helper finds this one in overlord-core, but the CLI uses its own private copy in cli/guard.rs, which also differs (it takes a `&Value` and ignores write and flush errors separately). That makes two look-alike helpers where only one is live, plus an import that is used only by dead code.
- **Refactor direction**: Delete `print_line` and the `std::io::Write` import from overlord-core/src/json.rs. Or, if one shared helper is wanted, make cli/guard.rs call `overlord_core::json::print_line(&value.to_string())` and delete the private copy (that file is in the api slice). Either way behaviour is unchanged.
- **Severity & priority**: low (reported low), priority 30, confidence 0.93, fixable safely: yes
- **Status**: open

### r5-design-api-2

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): cli::json helper bypassed; Output::Json(serde_json::to_value(..)) re-spelled with three different error mappings
- **Location**: crates/overlord/src/cli/mod.rs json (l.293-295) vs cli/api.rs:82, cli/ask.rs:96,123, cli/cron.rs:60, cli/guard.rs:79,408, cli/merge.rs:1629,1765, cli/restore_sync.rs:16, cli/reviewer.rs:12, cli/supervisor.rs:26, cli/vigie.rs:183; cli/secret.rs to_json (l.118-120)
- **Evidence**: cli/mod.rs:293 defines `pub(crate) fn json(value: impl Serialize) -> Result<Output, Error>` as a handler's serializable answer, and config.rs, lifecycle.rs, subject.rs, verbs.rs and merge.rs:1352/1524/1569 use it. The 13 sites listed inline the same conversion with three different spellings: `?` (the From impl in overlord-core/src/errors.rs:113 maps to Error::internal), `.map_err(Error::internal)`, and `.map_err(|e| Error::internal(e.to_string()))` in guard.rs. secret.rs adds a fourth private `to_json` that does the same thing. merge.rs uses both forms in one file: crate::cli::json at l.1352, and the inline form at l.1629 and l.1765.
- **Verification**: cli/mod.rs:293 json() exists, yet cron.rs:60, api.rs:82, restore_sync.rs:16, reviewer.rs:12, vigie.rs:183, ask.rs:97,124, guard.rs:80,409, merge.rs:1630,1766, supervisor.rs:27 inline serde_json::to_value with differing error mappings, and secret.rs:118 has a private to_json. All map to Error::internal, so output is identical and replacing with json() is behaviour-preserving; no files off-limits. Not a BUG.
- **Impact**: There is no behaviour difference today, since all three mappings end in Error::Internal(msg). But the one way a verb answers with JSON is written four ways, so a reader cannot tell whether the differences mean something, and a future change to the conversion, such as a different error kind, would miss most verbs.
- **Refactor direction**: Replace each `Ok(Output::Json(serde_json::to_value(x)<mapping>?))` with `json(x)` (or `crate::cli::json(x)`), and replace secret.rs's to_json with serde_json::to_value(..)? where a Value is needed. Output is byte-identical.
- **Severity & priority**: low (reported low), priority 30, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-design-daemon-2

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): stored-minutes-to-seconds conversion still inlined beside store::stored::stored_minutes (remainder of r4-design-daemon-3)
- **Location**: crates/overlord/src/sweeper/pass.rs minutes_to_seconds (l.102-111, used l.168, l.245); crates/overlord/src/reviewer/held.rs load_held window closure (l.122-126); also crates/overlord/src/swarm/self_close.rs close_pass (l.59-65) and crates/overlord/src/merge/ladder.rs minutes_as_seconds (l.~290-302), orch slice
- **Evidence**: store/stored.rs l.39-47 defines stored_minutes ('[stored_int] for a whole number of minutes, in seconds as the f64 every clock here compares against') and supervisor/tickets.rs + supervisor/stagnation.rs use it (stagnation wraps it with .max(60.0)). Yet sweeper/pass.rs keeps a private minutes_to_seconds (stored_int then `minutes as f64 * 60.0` with its own lint allow), reviewer/held.rs reads stored_int(...).max(1) then `f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0`, and swarm/self_close.rs repeats that i32-clamp spelling. merge/ladder.rs carries minutes_as_seconds, a body identical to sweeper's minutes_to_seconds (merge/slots/transitions.rs minutes_to_seconds is a deliberately different, refusing variant and is not counted). Three spellings (as-cast, i32 clamp, stored_minutes) of the same conversion, with different overflow behaviour for huge values.
- **Verification**: sweeper/pass.rs:103 minutes_to_seconds, reviewer/held.rs:124-125 and swarm/self_close.rs:65 re-spell minutes*60 beside store/stored.rs stored_minutes (l.45); merge/ladder.rs:294 duplicates sweeper's body. Caveat: held.rs and self_close clamp to i32::MAX while stored_minutes does not, so swapping changes behaviour only for absurd (>2^31 minute) values; sweeper's and ladder's exact-conversion copies are safely replaceable. Not a behaviour bug.
- **Impact**: The settings->seconds rule lives in four places with two overflow policies; a change (minimum of one minute, clamping) has to be repeated by hand, and readers must check each copy to know whether a window can be zero. Round 4 fixed the supervisor copies but these remained.
- **Refactor direction**: Use stored_minutes(db, key, SETTING, DEFAULT) (with .max(60.0) where a one-minute floor is wanted, as stagnation.rs does) in reviewer/held.rs and swarm/self_close.rs; in sweeper/pass.rs read the two settings with stored_minutes and delete minutes_to_seconds. Where the minute count is also printed (self_close's message), keep the stored_int read for the text only.
- **Severity & priority**: low (reported low), priority 30, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-design-node-1

- **Category**: Design principle adherence
- **Pattern**: SRP Violation: upgrade/run.rs mixes the CLI verbs, the apply/flip/rollback sequence, Vigie lifecycle, launchd plist/template control and HTTP calls to overlordd (re-report of round-1 design-daemon-4, deferred then; upgrade/run.rs is no longer held)
- **Location**: crates/overlord/src/upgrade/run.rs:1-1324 (non-test part)
- **Evidence**: 1324 non-test lines in one module. Concerns by seam: identity/hand-off/cancel/resolve verbs (Identify l.64, request_hand_off l.287, cancel_run l.244, resolve l.358, upgrade l.393, rollback_run l.427, record_apply l.451); overlordd HTTP (health_commit l.506, quiesce_daemon l.526, HttpClient::new at l.509/531/893); Vigie lifecycle (VigieSeen l.559, vigie_plist l.779, point_vigie_plist l.790, reload_vigie l.845, vigie_seen l.868, vigie_version l.892, ensure_vigie l.916, restore_vigie l.964); launchd/templates (templates l.693, place_job_script l.719, kickstart l.731, kickstart_label l.736, Loaded/loaded/plan_templates l.1037-1110); flip/health/commit/rollback (Flip l.1128, await_health l.1149, commit_upgrade l.1168, roll_back l.1199, upgrade_to l.1222). Round 1 reported it medium and deferred it because upgrade/** was held; the off-limits list for round 5 holds only upgrade/queue.rs.
- **Verification**: upgrade/run.rs has its non-test body in lines 1-1324 (tests start at :1325) mixing hand-off verbs, HTTP to overlordd, Vigie lifecycle, launchd templates and flip/health. The file is not held (only upgrade/queue.rs is open, #196). Splitting into submodules (vigie, launchd) is behaviour-preserving but a large mechanical move; medium overstated for pure size.
- **Impact**: Any change to Vigie management, plist handling, the daemon's HTTP contract or the CLI verbs edits the same 2700-line file (tests included) and its shared fixture; readers must page through unrelated launchd/Vigie code to follow the flip.
- **Refactor direction**: Split along the existing seams: upgrade/apply.rs (Flip, upgrade_to, await_health, commit_upgrade, roll_back, restart_core), upgrade/vigie.rs (VigieSeen and the vigie_* functions, point_vigie_plist), upgrade/launchd.rs (templates, plan_templates, Loaded, place_job_script, kickstart*), leaving run.rs with the CLI verbs and deps; move each group's tests with it.
- **Severity & priority**: low (reported medium), priority 30, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-design-rustlib-2

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): poison-tolerant mutex locking inlined across the library crates while the helper lives only in the overlord crate
- **Location**: crates/overlord-core/src/exec.rs l.393-395 (pipe reader), l.415 (bytes), l.748-750 and l.758-760 (FakeExec); crates/overlord-core/src/clean.rs Cleaner::held (l.61-63); crates/overlord-core/src/http.rs HttpRoutes::lock (l.124-128); crates/overlord-core/src/clock.rs FakeClock state (l.153-155); crates/overlord-db/src/lib.rs testdb (l.504-506)
- **Evidence**: crates/overlord/src/locks.rs:1-8 says 'The crate's one way to take a std mutex' and defines `lock` as `mutex.lock().unwrap_or_else(PoisonError::into_inner)`. overlord-core and overlord-db cannot reach that crate, so they write the same expression 8 times: 4 inline, plus 3 private `held`/`lock`/`state` wrappers that are the same body under different names. Round 4 moved overlord's own copies onto crate::locks::lock (r4-design-api-3, r4-design-node-3) but left the library side alone.
- **Verification**: The same `lock().unwrap_or_else(PoisonError::into_inner)` expression is inline at overlord-core exec.rs:395,415,750,760, clean.rs:62, clock.rs:154, http.rs:127 and overlord-db lib.rs:506, while crates/overlord/src/locks.rs:7 holds the helper (overlord-db depends on overlord-core, so a core helper is reachable by both). Note overlord itself still has inline copies too (merge/facts.rs:425, merge/attach.rs:33, ci_main/pass.rs:157), so round 4 adoption is incomplete. Real but minor duplication; a shared helper in overlord-core is behaviour-preserving.
- **Impact**: The poison policy ('a holder that panicked must not stop every later user') has two homes: overlord::locks and these hand-written copies in the crates it depends on. A change to that policy, such as logging the poisoning, would reach only one of them. The lower crates also have no shared helper to reach for, so new code there will copy the expression again.
- **Refactor direction**: Move `lock` into overlord-core (e.g. `overlord_core::locks::lock`, std-only, no runtime needed). Have crates/overlord/src/locks.rs re-export it or point its callers at it. Replace the 8 copies in overlord-core and overlord-db, the three private wrappers included, with the shared helper.
- **Severity & priority**: low (reported low), priority 30, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-dead-daemon-2

- **Category**: Dead code and unused artifacts
- **Pattern**: Production export used only by tests (ungated test oracle)
- **Location**: crates/overlord/src/telemetry/attributes.rs ATTR_KEYS (lines 39-66)
- **Evidence**: pub const ATTR_KEYS: [&str; 26] has no production reader. The scanner over every .rs file in crates/ (comment lines excluded, #[cfg(test)] items and tests/ paths classed as test) finds it only at crates/overlord/src/tests/telemetry.rs:16 (import) and :439 (ATTR_KEYS.contains in the privacy test). Every emitter uses the individual constants (WORKSPACE, JOB_ID, ...), which do have production readers. The module doc (attributes.rs:1-2) itself calls it 'the allowlist the privacy test holds every export to'.
- **Verification**: ATTR_KEYS (crates/overlord/src/telemetry/attributes.rs:39) is read only by crates/overlord/src/tests/telemetry.rs:439; otel.rs:75 mentions it only in a doc comment. Neither file is off-limits. Adding #[cfg(test)] is safe since the test lives in the same crate; the otel.rs doc link is plain text, so it won't break rustdoc.
- **Impact**: A 26-entry array is compiled into the binary and exported from the library only for one test; readers can mistake it for a runtime allowlist that filters exports, which nothing enforces at runtime.
- **Refactor direction**: Mark ATTR_KEYS #[cfg(test)] (keeping it next to the constants so a new key is added in the same file), as round 3/4 did for IDLE_NUDGE and lets_skill_through.
- **Severity & priority**: low (reported low), priority 28, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-arch-api-3

- **Category**: Architecture coherence
- **Pattern**: Split ownership of web_sessions with a re-export path: the API's session module re-exports web_sessions items, giving two import paths and two copies of the validity rule
- **Location**: crates/overlord/src/api/auth/sessions.rs:10 (pub use crate::web_sessions::{ABSOLUTE_SECONDS, live_session}), session_for l.67-100 (validity check l.90); crates/overlord/src/web_sessions.rs live_session l.14-25; importers api/routes/events.rs:9 (via api::auth::sessions), capability.rs:18 (via web_sessions)
- **Evidence**: web_sessions.rs states the rows and ceremonies are api::auth::sessions', and api/auth/sessions.rs re-exports web_sessions' live_session and ABSOLUTE_SECONDS, so live_session is imported as crate::api::auth::sessions::live_session in api/routes/events.rs:9 and as crate::web_sessions::live_session in capability.rs:18. The 'session still stands' predicate is written twice: web_sessions.rs:24 `expires > now && now - created <= ABSOLUTE_SECONDS` and api/auth/sessions.rs:90 `expires_ts <= now || now - created_ts > ABSOLUTE_SECONDS`, over the same web_sessions table. Round 4 fixed the same kind of re-export shim in api/auth/mod.rs (r4-arch-api-2).
- **Verification**: api/auth/sessions.rs:10 re-exports web_sessions::{ABSOLUTE_SECONDS,live_session}, used via two paths (events.rs:9 vs capability.rs:18), and the expiry predicate is written at web_sessions.rs:24 and sessions.rs:90 (inverted form, same semantics). Fix is a behaviour-preserving import change plus a shared predicate; tests/api_auth.rs:12 imports through the re-export and its import line would need updating (not deleting tests).
- **Impact**: Two modules own the web_sessions table and its expiry rule; a change to session validity (e.g. the rotation grace window, which session_for bounds by prev_until while live_session does not) must be made in both, and readers find the same function under two paths.
- **Refactor direction**: Drop the pub use at api/auth/sessions.rs:10 (import web_sessions directly, update api/routes/events.rs:9 to crate::web_sessions::live_session) and have session_for call one shared expiry predicate defined in web_sessions.rs.
- **Severity & priority**: low (reported low), priority 25, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-arch-daemon-1

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction / shotgun surgery: subjects (tickets) table read by raw SQL outside store/
- **Location**: crates/overlord/src/vigie/reconcile.rs:69-74; telemetry/gauges.rs:40-43; memory/corpus.rs:144-146; supervisor/stagnation.rs:1041-1044; watcher/calibration.rs:126-135,202-204
- **Evidence**: Each module embeds its own SELECT/JOIN on `subjects` (closed_ts, workspace/slug columns) although store::tickets owns the table and already exposes open_tickets, newest_open_with_prefix, HELD_OPEN_TICKET_SQL. Round 2/3 fixed other callers; these remain.
- **Verification**: Raw subjects SQL still sits outside store in vigie/reconcile.rs:71, telemetry/gauges.rs:42, memory/corpus.rs:146, supervisor/stagnation.rs:1043 and watcher/calibration.rs:132,204. Some are bespoke joins/aggregates, so only the simple readers (closed_ts, corpus rows, counts) are worth moving; moving SQL text unchanged into store::tickets is behaviour-preserving. No behaviour bug.
- **Impact**: A change to the subjects schema (closed_ts semantics, slug scoping) must be mirrored across non-store files; store cannot guarantee its own invariants.
- **Refactor direction**: Add narrow readers to store::tickets (is_closed, counts_by_workspace, corpus rows, closed-ticket timings) and call them; SQL text unchanged.
- **Severity & priority**: low (reported low), priority 25, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-arch-daemon-3

- **Category**: Architecture coherence
- **Pattern**: Misplaced shared type: BoxFuture still reached through rpc::backend re-export
- **Location**: crates/overlord/src/rpc/backend.rs:21 (pub use crate::future::BoxFuture); importers: api/setup.rs:14, ci_main/pass.rs:32, daemon/boot.rs:18, github_app/{http,source}.rs, github_broker.rs:11, hindsight/hooks.rs:12, mcp_auth/{login,omp_mcp,pass}.rs, memory/{embed,hooks}.rs, mesh.rs:23, mimic/sync.rs:16, notice.rs:13, pins_pass.rs:17, prompts/unreadable_pin.rs:15, vigie/reconcile.rs:28, watch429/{pass,ticket}.rs, telemetry/pass.rs:175
- **Evidence**: crate::future::BoxFuture is the owner (future.rs:8) but ~25 non-rpc modules in this slice still `use crate::rpc::backend::BoxFuture`, so pass/hook traits depend on the rpc module for a generic alias.
- **Verification**: future.rs:8 owns BoxFuture, but rpc/backend.rs:21 and rpc/mod.rs:6 re-export it and ~55 files import it via rpc::backend. Removing the re-export requires editing off-limits files (session_host.rs, node/follow.rs, node/uplink.rs, node/offline.rs-adjacent tests, rpc/remote/fake_node.rs), so a complete clean cutover is not possible this round.
- **Impact**: Generic modules (github_app, mesh, notice, hindsight) depend on rpc for a type; the re-export can never be removed.
- **Refactor direction**: Re-point imports to crate::future::BoxFuture and delete the re-export in rpc/backend.rs.
- **Severity & priority**: low (reported low), priority 25, confidence 0.85, fixable safely: no
- **Status**: open

### r5-arch-node-2

- **Category**: Architecture coherence
- **Pattern**: Inverted layering / second state-dir resolver: daemon token broker resolves the state dir through the guard hook's helper
- **Location**: crates/overlord/src/github_broker.rs:source_for_daemon (lines 131-160, call at ~138: crate::guard::session::state_dir(env)); crates/overlord/src/guard/session.rs:76 state_dir
- **Evidence**: source_for_daemon, run inside overlordd, finds the GitHub App key dir with crate::guard::session::state_dir — the session-side guard hook's resolver (keeps an empty OVERLORD_STATE_DIR as '', skips refuse_live). Everywhere else in the daemon the state dir comes from overlord_core::state::StateDir::resolve (e.g. browser/mod.rs:184, browser/http.rs:179, api/mod.rs:368, cli/node.rs:597), which validates the path via env_path and refuse_live. Only github_broker.rs, api/mod.rs and cli/jobs.rs import guard::session::state_dir.
- **Verification**: github_broker.rs:138 calls guard::session::state_dir (guard/session.rs:76, which keeps an empty OVERLORD_STATE_DIR and skips refuse_live) while StateDir::resolve (overlord-core state.rs:135) validates via env_path and refuse_live; the two disagree on empty/relative values, so this is a minor BUG on an edge input (app token source reads a different dir). Fix by using StateDir::resolve and mapping its error to RefusingSource, but that changes behaviour on those edge inputs (and refuse_live may refuse in test setups), so not strictly behaviour-preserving.
- **Impact**: The daemon's token source depends on the guard hook module for a state-dir fact, and the two resolvers disagree on an empty or relative OVERLORD_STATE_DIR: with OVERLORD_STATE_DIR='' StateDir::resolve and this call point at different directories, so `github.token-source = app` can report 'no GitHub App is registered' while the rest of overlordd reads the right state dir.
- **Refactor direction**: Resolve the dir with StateDir::resolve(env) in source_for_daemon (mapping its error into RefusingSource like the other arms), or have the caller pass the daemon's StateDir in; keep guard::session::state_dir for the hook.
- **Severity & priority**: low (reported low), priority 25, confidence 0.8, fixable safely: no
- **Status**: open

### r5-arch-rustlib-2

- **Category**: Architecture coherence
- **Pattern**: Test fixture shipped in the production library
- **Location**: crates/overlord-db/src/lib.rs:475-520 (static TEMPLATE, pub fn testdb)
- **Evidence**: `pub fn testdb()` and its `TEMPLATE` static (which runs every migration into an in-memory db) compile unconditionally. Their docs say a failure is 'a bug in the test infrastructure'. Every caller in crates/overlord sits in a #[cfg(test)] module or src/tests/: a scan of each non-tests/ hit against the file's first #[cfg(test)] line found no production caller. The same crate already gates its other test-only path behind the `unsynced` feature (lib.rs:313, Cargo.toml: 'Only overlord's [dev-dependencies] enable it'), and core gates FakeClock/FakeExec behind `fakes`. A test-kit crate, overlord-testkit, also exists.
- **Verification**: overlord-db/src/lib.rs:475-520 compiles TEMPLATE and pub testdb unconditionally; every caller I checked (api/web.rs, approvals.rs, capability.rs, session_access.rs, vocab.rs, loop_.rs) sits after a #[cfg(test)] line, and crates/overlord/tests and examples have none. Gating behind cfg(any(test, feature="unsynced")) is behaviour-preserving since overlord's dev-dependency already enables unsynced; the feature name then covers two concerns, so a dedicated feature may be cleaner. Some callers are in off-limits test files but need no edit.
- **Impact**: The db crate's public API offers a test helper next to the real `Db::open`, which goes against the crate's own convention for test-only code. The template migration code ships in every binary.
- **Refactor direction**: Gate `TEMPLATE` and `testdb` behind `#[cfg(any(test, feature = "unsynced"))]`, or a dedicated `fakes` feature that overlord's dev-dependency already enables, to match `unsynced` and core's `fakes`.
- **Severity & priority**: low (reported low), priority 25, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-arch-web-1

- **Category**: Architecture coherence
- **Pattern**: Layer inversion reintroduced by round 4: shared lib/ depends on a feature module (lib/visitState -> features/chat/drafts)
- **Location**: web/src/lib/visitState.ts:2 (import { composerDrafts } from "@/features/chat/drafts"), used at :13, :18, :23, :28; web/src/features/chat/drafts.ts:1-5 (export const composerDrafts)
- **Evidence**: rg over web/src/lib and web/src/components for imports of @/features finds exactly one hit: lib/visitState.ts:2. visitState.ts (added by round 4 #186 to fix r4-arch-web-3) is imported by main.tsx:10, pwa.ts:17 and features/shell/Footer.tsx:47, and itself reaches up into features/chat/drafts.ts for the composer-draft singleton. Round 1 arch-web-1 ('shared lib/ and components/ depend on feature modules') was fixed and the rest of lib/ and components/ now import only @/lib, @/components and @overlord/{core,api}. The three app-wide stores follow three different placements: the ask-draft singleton lives in packages/core (@overlord/core/asks/drafts, clearDrafts/carryAskDrafts), the notification store singleton lives in lib/notify.ts:18 (createNotifyStore over tabStore), and the composer-draft singleton (createDraftStore(browserStore), 1 statement) lives in features/chat/drafts.ts and is used …
- **Verification**: web/src/lib/visitState.ts:2 imports composerDrafts from @/features/chat/drafts (used at :13,:18,:23,:28), a lib->feature edge introduced by round 4's visitState fix (scan-round-4.md:1172-1175 proposed lib/visitState.ts). drafts.ts is a 5-line singleton over createDraftStore(browserStore), only depending on core and lib/storage, so moving it into lib/ is behaviour-preserving; importers are useComposerDraft.ts:11 plus tests (Composer.test, footer.test, visitState.test, test/setup.ts) needing import path updates only. None of these files are off-limits. Not a BUG; pure layering refactor.
- **Impact**: The one remaining lib->feature edge means lib/ cannot be loaded or tested without the chat feature (lib/visitState.test.ts and test/setup.ts import features/chat/drafts), and a reader cannot predict where an app-wide visit-scoped store belongs: core, lib or the owning feature. A future store added to visitState following this precedent widens the inversion.
- **Refactor direction**: Move the composerDrafts singleton (createDraftStore(browserStore)) into lib/ beside the other visit-scoped stores (e.g. into lib/visitState.ts itself or lib/composerDrafts.ts, as lib/notify.ts does for the notification store) and have features/chat/useComposerDraft.ts import it from there; delete features/chat/drafts.ts and update the two test imports.
- **Severity & priority**: low (reported low), priority 25, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-api-1

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: two `Principal` enums whose `Session` variants mean different things
- **Location**: crates/overlord/src/api/http.rs:26-44 (enum Principal: Child, Session); crates/overlord/src/caller.rs:29-36 (enum Principal::Session); translation at crates/overlord/src/api/routes/verb.rs:88-95 (principal_of)
- **Evidence**: api::http::Principal::Session is a passkey web session of the user (subject, csrf, session_id, set_cookies), and the agent session is api::http::Principal::Child { session, workspace }. caller::Principal::Session { name, workspace } is the agent session. verb.rs:90-94 maps http `Child` to caller `Session` and http `Session` to caller `User`. Both types are imported as plain `Principal`: api/routes/* and vigie/forward.rs use the http one, cli/verbs.rs:415, vigie/verbs.rs:129 and api/verbs.rs:14 use the caller one. Code such as `Some(Principal::Session { .. })` (http.rs:337, events.rs:83, artifacts.rs:237) means the user, while the same pattern in cli/verbs.rs:415 means an agent session.
- **Verification**: Two Principal enums exist (api/http.rs:26-44, caller.rs:29-36) with Session meaning user vs agent session; translation at verb.rs:88-95 is real. But renaming the http variants/enum requires editing off-limits api/routes/artifacts.rs (uses Principal::Child/Session at 132,168,200,237) and api/mod.rs, and a rename of the caller side spans cli/vigie; the mix-up is a clarity risk, not a present bug, so medium is overstated.
- **Impact**: A reader, or an agent editing an access check, has to work out which `Principal` is imported before reading any match arm. Mixing up the two `Session` variants gives the user's rights to an agent session, or the reverse. The only guard against that is the import line.
- **Refactor direction**: Name the web variant after what it holds (e.g. `Principal::WebSession` or `Passkey`) and the agent variant the same in both enums (`Child` -> `AgentSession`, or caller's `Session` -> `Child`), or rename the http enum to `ApiPrincipal`, so a match arm reads the same anywhere.
- **Severity & priority**: low (reported medium), priority 25, confidence 0.85, fixable safely: no
- **Status**: open

### r5-clarity-rustlib-3

- **Category**: Code clarity
- **Pattern**: Unnamed retry interval beside named ones
- **Location**: crates/overlord-db/src/lib.rs:292-306 (wal)
- **Evidence**: `std::thread::sleep(std::time::Duration::from_millis(5));` in the WAL-switch retry loop, while the same file names every other lock timing (`BUSY_TIMEOUT`, `BUSY_POLL`, `YIELD_LIMIT`, lines 40-49) with a comment on why.
- **Verification**: overlord-db lib.rs:302 sleeps a bare 5 ms in the WAL-switch retry, unlike the named BUSY_POLL (1 ms, :40-49). Name it (e.g. WAL_RETRY) with a reason, keeping 5 ms so behaviour is unchanged; do not swap to BUSY_POLL.
- **Impact**: A reader cannot tell whether 5 ms is deliberately different from BUSY_POLL (1 ms) or an oversight.
- **Refactor direction**: Use BUSY_POLL, or name it (e.g. `WAL_RETRY`) with a one-line reason next to the other constants.
- **Severity & priority**: low (reported low), priority 25, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-web-2

- **Category**: Code clarity
- **Pattern**: Magic numbers in colour-ramp logic
- **Location**: web/src/features/usage/UsageLine.tsx:35-45 gaugeTone
- **Evidence**: Thresholds 50 and 75 and the factor 4 (= 100/(75-50), the width of each ramp step) appear as bare literals in six places; only the doc comment explains them in prose.
- **Verification**: UsageLine.tsx gaugeTone uses 75, 50 and factor 4 as six bare literals (lines ~38-44); the doc comment explains them in prose only. Naming WARN_AT/DESTRUCTIVE_AT and deriving the factor is output-identical.
- **Impact**: Retuning a threshold requires changing the factor by hand; a mismatch makes the colour jump or overshoot 100%.
- **Refactor direction**: Name WARN_FROM = 50, DANGER_FROM = 75 and compute the mix as ((used - from) / (to - from)) * 100 via a small ramp helper.
- **Severity & priority**: low (reported low), priority 25, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-orch-1

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing record, holder notice and orchestrator notice, nesting 5 deep, 6 parameters
- **Location**: crates/overlord/src/merge/ci_red.rs: tell_red_checks (lines 170-266)
- **Evidence**: 97-line body; for-loop over untold checks nests `if let FailedStep::Read` > `if let Some(link)` (record_step with 7 args) and `if tell_holder` > `match` > `Ok(told)`/`Err`, then a second `match tell_orchestrator_on` with its own Ok/Err arms; takes (s, exec, t, head, red, now) = 6 params and re-derives `s.db()` four times. Three distinct jobs (persist failed step, tell holder, tell orchestrator) share one loop body and a `holder_told` flag threads state between them.
- **Verification**: merge/ci_red.rs:170-266 tell_red_checks loops over untold checks and in one body persists the failed step (record_step, nested if-let), tells the holder (holder_told flag) and then the orchestrator; it re-derives s.db() several times. File is not off-limits. Splitting the per-check body into helpers is behaviour-preserving if event order and log text are kept.
- **Impact**: Hard to unit-test each notification path alone; the holder_told flag couples the two notices so a change to one risks the other.
- **Refactor direction**: Extract `record_failed_step(db,key,t,head,check,&step)`, `tell_holder_of(s,t,pr,head,check,&step,now)->Result<bool>` and `tell_orchestrator_of(...)`; the loop body becomes three calls with early `continue`.
- **Severity & priority**: low (reported medium), priority 25, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-orch-3

- **Category**: Appropriate complexity
- **Pattern**: Long function with nested squash-message block and 7 parameters
- **Location**: crates/overlord/src/merge/land.rs: merge (lines 612-695)
- **Evidence**: 84 lines, params (s,exec,slot,pr,view,auth,now); the `let message = if squash_subject_required {...} else {None}` block holds an async for-loop collecting carried views, a MergedPr build and a `match squash_message` with an early send_back return, then spawn_blocking merge and result handling follow in the same body. Two send_back exits plus the admin/merge call mix message building and merging.
- **Verification**: merge/land.rs:612-695 merge has 7 params and an inline squash-message block (async carried-view loop, MergedPr build, match with early send_back return). Extracting it into a helper is behaviour-preserving. Not a BUG.
- **Impact**: The squash-subject policy cannot be tested without driving the whole merge; adding a rule lengthens an already deep block.
- **Refactor direction**: Extract `squash_message_for(s,exec,slot,pr,view) -> Result<Result<Option<String>, SendBack>, Error>` so merge reads: gate, message, merge_pr, outcome.
- **Severity & priority**: low (reported low), priority 25, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-dead-web-1

- **Category**: Dead code and unused artifacts
- **Pattern**: Unused runtime dependency: web declares a package only @overlord/core imports
- **Location**: web/package.json dependencies["match-sorter"] (line 52)
- **Evidence**: rg -n 'match-sorter' over the repo (minus node_modules and lockfiles) finds imports only in packages/core/src/chat/SlashMenu.ts:4 and packages/core/src/settings/search.ts:8; packages/core/package.json:16 declares it there itself. No file under web/ (src, scripts, .storybook, vite*.ts) imports it. Its sibling core-only dependencies (croner, cronstrue, yaml) are not repeated in web/package.json, so web does not need to list core's dependencies for resolution. web/bun.lock:28,98 locks it twice.
- **Verification**: web/package.json:52 declares match-sorter, but rg finds imports only in packages/core/src/chat/SlashMenu.ts:4 and packages/core/src/settings/search.ts:8; packages/core declares it itself (package.json:16). web/bun.lock lists it in both the web workspace (line 28) and the ../packages/core workspace (line 98), while croner, cronstrue and yaml are not in web/package.json, so removal is safe. Neither web/package.json nor web/bun.lock is off-limits; the lockfile must be regenerated.
- **Impact**: A package web never imports is declared, locked and upgraded twice, and a reader of web/package.json is led to look for a web-side use that does not exist. Same kind as round 2's r2-dead-web-2 (@shadcn/react), which was fixed.
- **Refactor direction**: Remove "match-sorter" from web/package.json dependencies and refresh web/bun.lock; packages/core keeps declaring it.
- **Severity & priority**: low (reported low), priority 25, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-design-daemon-1

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): a file's mtime as epoch time re-derived at every call site, in three different units
- **Location**: crates/overlord/src/supervisor/stagnation.rs mtime_of (l.582-590); crates/overlord/src/memory/index.rs mtime_of (l.61-66); crates/overlord/src/plugins/dev.rs file_print closure (l.98-106); crates/overlord/src/plugins/files.rs (l.84-90, l.185-191); crates/overlord/src/processes/files.rs (l.187-194); crates/overlord/src/catalog.rs read (l.~182-188); crates/overlord/src/doctor/host.rs rc_stamp (l.250-262); also swarm/reconcile.rs mtime_of (l.161-166, orch slice)
- **Evidence**: The chain metadata(path) -> modified() -> duration_since(UNIX_EPOCH) -> as_secs_f64/as_nanos/ms is hand-written at 8+ sites. Two private functions share the name mtime_of with near-identical bodies (stagnation.rs l.582-590 and swarm/reconcile.rs l.161-166 both take a path and return Option<f64> seconds; memory/index.rs mtime_of takes Metadata and maps a missing mtime to 0.0). plugins/dev.rs and plugins/files.rs spell the same nanosecond-string fingerprint (`.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos().to_string())`) three times, differing only in the JSON tuple order around it. processes/files.rs converts to ms with `* 1000.0`, doctor/host.rs through overlord_core::clock::to_ms.
- **Verification**: The metadata->modified->duration_since(UNIX_EPOCH) chain is hand-written in supervisor/stagnation.rs:582 and swarm/reconcile.rs:162 (identical Option<f64> mtime_of), memory/index.rs:61 (0.0 fallback), plugins/dev.rs:103, plugins/files.rs:88,190 (nanos string) and processes/files.rs:189; none of these files are held. A shared helper is feasible, but each site needs its own unit/fallback, so the gain is small and the callers must keep their None handling.
- **Impact**: No single owner for 'a file's modification time on the crate's clock scale': each site picks its own unit and its own answer for a missing or pre-epoch mtime (None, 0.0, '-', Null), so a change of rule (e.g. treating a pre-epoch mtime) must be found and applied at every copy; the identical private mtime_of in two subsystems invites drift.
- **Refactor direction**: Add one helper next to the clock helpers (e.g. crate::time or overlord_core::clock): `mtime_seconds(&Metadata) -> Option<f64>` (and a path variant); build the ms/nanos forms from it at the few sites that need them, and delete the per-module mtime_of copies. Keep each caller's own fallback for None.
- **Severity & priority**: low (reported low), priority 25, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-design-web-2

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): a second labelled-field component with a weaker id scheme
- **Location**: web/src/features/settings/McpServers.tsx Field (l.291-308) vs web/src/features/setup/Field.tsx Field (l.15-55) and packages/core/src/fieldIds.ts useFieldIds
- **Evidence**: McpServers' Field derives the control id from the label text (`mcp-add-${label.replaceAll(/\W+/gu, "-").toLowerCase()}`) and renders the hint as a bare <span> not referenced by aria-describedby. setup/Field.tsx is the same label/control/hint column built on useFieldIds (useId-based ids, hint and error wired through aria-describedby), and AskControl.tsx uses useFieldIds too.
- **Verification**: web/src/features/settings/McpServers.tsx:291-308 defines a local Field with a label-text-derived id and a hint <span> not tied via aria-describedby, while setup/Field.tsx:27 uses useFieldIds. Real duplication with a weaker a11y scheme; not off-limits. Fix (useId/useFieldIds in the local Field or shared Field) adds aria-describedby and changes ids, so it is only mildly behaviour-changing in DOM attributes; tests selecting by label should still pass.
- **Impact**: The add-server dialog's hints are not announced with their input, and ids built from label text collide if two dialogs or two fields with the same label are mounted; fixes to the shared field (error line, required marking) do not reach this form.
- **Refactor direction**: Build AddServerDialog's StdioFields/HttpFields on the shared Field (move setup/Field.tsx to components/ if it is to be shared across features) or at least on useFieldIds, and delete the local Field.
- **Severity & priority**: low (reported low), priority 25, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-arch-rustlib-1

- **Category**: Architecture coherence
- **Pattern**: Circular module dependency: core::processes and core::guard import each other
- **Location**: crates/overlord-core/src/processes/load.rs:6 (use crate::guard::rules::context::assignment); crates/overlord-core/src/guard/builds.rs:10 (use crate::processes::load::segments); crates/overlord-core/src/processes/mod.rs
- **Evidence**: guard::builds imports processes::load::segments, and processes::load imports guard::rules::context::assignment, so guard -> processes -> guard. processes/mod.rs holds only `load`, whose doc says it is 'What the guard and the process queue both read of a command'. Its one non-core consumer is overlord/src/processes/load.rs:6. The name `processes::load` copies the daemon's `overlord::processes::load` module, even though the code it holds is a shell-word splitter.
- **Verification**: core/src/guard/builds.rs:10 imports processes::load::segments, and processes/load.rs:6 imports guard::rules::context::assignment: a real intra-crate cycle (clean.rs also uses assignment). A pure refactor moving segments/assignment to a neutral module is feasible; none of the files is off-limits (guard/shell.rs is not touched).
- **Impact**: The command-word splitter is neither a guard leaf nor a neutral helper. Changing the guard's assignment parser silently changes how the process queue prices a command. The module name makes readers look for the daemon's process queue in core.
- **Refactor direction**: Give the shared splitter one neutral home that depends on nothing in guard, for example a core `command_words` module that holds both `segments`/`command_words` and `assignment`. guard::rules::context and the queue both import it, so the cycle and the one-file `processes` module go away.
- **Severity & priority**: low (reported low), priority 22, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-daemon-3

- **Category**: Code clarity
- **Pattern**: Boolean flag parameters whose call sites read as bare true/false
- **Location**: crates/overlord/src/pins.rs:530 (checked_body), :557 (checked), :630 (default_expiry), call sites :1092, :1194; crates/overlord/src/memory/embed.rs:36 (Embedder::embed), call sites memory/index.rs:190, memory/recall.rs:141
- **Evidence**: pins.rs:1092 `checked(w, false)` and :1194 `default_expiry(now, false, set.as_ref(), ...)` pass `doc: bool` as a bare literal while the same value is elsewhere derived from `input.doc.is_some()` (:996, :1004); default_expiry matches on `(doc, until)` with `(true, _)`. memory/index.rs:190 `model_seam.embed(texts, false)` vs recall.rs:141 `embedder.embed(vec![req.query.clone()], true)`: `query: bool` selects query vs passage embedding.
- **Verification**: Embedder::embed(texts, query: bool) at memory/embed.rs:36 is called with bare true/false at index.rs:190, recall.rs:141 and embed.rs:421; pins.rs:530 checked_body(value, doc: bool) and the checked(w, false) call at pins.rs:1092 are likewise opaque. Real readability smell, not a bug; an enum change touches a trait with several impls (embed.rs:66, :206) but is behaviour-preserving.
- **Impact**: At the call site `false`/`true` says nothing about whether the pin is a document or whether text is a query or a passage; swapping the flag compiles and produces wrong expiry or wrong-mode embeddings.
- **Refactor direction**: Replace with small enums (e.g. `PinKind::{Doc, Note}`, `EmbedAs::{Query, Passage}`) or pass the Option the flag is derived from.
- **Severity & priority**: low (reported low), priority 22, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-clarity-daemon-7

- **Category**: Code clarity
- **Pattern**: Magic numbers: short-sha length 7 spelled inline
- **Location**: crates/overlord/src/reviewer/requests.rs:170; crates/overlord/src/supervisor/push.rs:60, :75
- **Evidence**: requests.rs:170 `let short: String = sha.chars().take(7).collect();`; push.rs:60 `.map(|s| s.chars().take(7).collect::<String>())`; push.rs:75 `c.head.chars().take(7).collect()`. sha.rs:25 already defines `pub fn short(sha: &str) -> &str`.
- **Verification**: take(7) is spelled at reviewer/requests.rs:170, supervisor/push.rs:60 and :75 while crate::sha::short (sha.rs:25) exists. Not a BUG for hex SHAs; short() slices bytes (get(..7)) vs chars, which differs only for non-ASCII input, so replacing is behaviour-preserving for real SHAs (push.rs sites need .to_owned()/String conversion).
- **Impact**: Three separate spellings of the abbreviated-commit width in user-facing text; changing it means finding each literal.
- **Refactor direction**: crate::sha::short already exists (sha.rs:25); call it from these three sites instead of re-spelling take(7).
- **Severity & priority**: low (reported low), priority 22, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-clarity-orch-2

- **Category**: Code clarity
- **Pattern**: Magic number and duplicated unit conversion: minutes to seconds (60) re-implemented under different names
- **Location**: crates/overlord/src/merge/ladder.rs:294 minutes_as_seconds; store/sessions.rs:275 seconds; swarm/self_close.rs:65; store/stored.rs:45 stored_minutes; merge/slots/transitions.rs:21 minutes_to_seconds; rpc/hosting.rs:216
- **Evidence**: stored_minutes (store/stored.rs:45) is stored_int(..) as f64 * 60.0 and is the shared helper (used by supervisor/tickets.rs, stagnation.rs). ladder.rs `minutes_as_seconds` (i64 as f64 * 60.0) and sessions.rs `seconds` (minutes.saturating_mul(60) as f64) are the same conversion with their own cast #[expect]/#[allow] blocks; self_close.rs:65 inlines `f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0` (a third clamping variant) after calling stored_int; transitions.rs adds a refusing variant. Four names (seconds, minutes_as_seconds, minutes_to_seconds, stored_minutes) and a bare 60 for one operation, with different overflow behaviour (exact, saturating, clamped, refusing) that is only explained in doc comments.
- **Verification**: The minutes-to-seconds conversion exists in ladder.rs:294 (exact), store/sessions.rs:275 (saturating), self_close.rs:65 (i32-clamped), stored.rs:46 (exact, shared), transitions.rs:21 (refusing) and rpc/hosting.rs:216 (Duration), with bare 60 each time. The differences are documented and only differ for absurd values, so unifying ladder/sessions/self_close onto one helper is feasible but self_close's clamp and sessions' saturation need care to stay output-identical; mostly cosmetic.
- **Impact**: A reader must diff the variants to learn whether the behavioural differences are deliberate; the bare 60 and lint-allow boilerplate are repeated.
- **Refactor direction**: One named SECONDS_PER_MINUTE and one minutes->f64-seconds helper (next to stored_minutes); have ladder, sessions and self_close call stored_minutes / that helper, keeping only the refusing variant in transitions.rs under a name that says it refuses.
- **Severity & priority**: low (reported low), priority 22, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-clarity-rustlib-5

- **Category**: Code clarity
- **Pattern**: Same helper under two names
- **Location**: crates/overlord-db/src/state/kinds.rs:216 (opt_str) and crates/overlord-db/src/state/upgrade_fold.rs:145 (opt)
- **Evidence**: Both are `fn(v: Option<&str>) -> Value { v.map_or(Value::Null, Value::from) }`, byte-identical bodies, named `opt_str` in one module and `opt` in its sibling.
- **Verification**: kinds.rs:216 opt_str and upgrade_fold.rs:145 opt have identical bodies; upgrade_fold already imports from super::kinds (:14). Make opt_str pub(super) and use it; trivial and safe.
- **Impact**: Two names for one concept inside one module tree; a reader looks for a difference that is not there.
- **Refactor direction**: Keep one `pub(super) fn opt_str` in kinds.rs and use it from upgrade_fold.rs.
- **Severity & priority**: low (reported low), priority 22, confidence 0.9, fixable safely: yes
- **Status**: open

### r5-clarity-web-3

- **Category**: Code clarity
- **Pattern**: Unnamed magic literal in render logic
- **Location**: web/src/features/shell/MainOffline.tsx:40
- **Evidence**: `now - since.current < 60_000` decides whether to show "since …"; no name says it is the grace period before the outage duration is shown.
- **Verification**: MainOffline.tsx:40 compares against an unnamed 60_000 grace period before showing the outage duration. A named constant is a trivial, safe change.
- **Impact**: Intent must be guessed; same value is separately named DAY_CHECK_MS elsewhere, so readers cannot tell if it is related.
- **Refactor direction**: Extract `const SHOW_SINCE_AFTER_MS = 60_000` at module top.
- **Severity & priority**: low (reported low), priority 22, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-api-3

- **Category**: Appropriate complexity
- **Pattern**: Long function with sequential phases and repeated re-lock/re-lookup of the same entry
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: handshake_steps (lines ~695-790)
- **Evidence**: ~95 lines: select on ready vs timeout (with entry mutation in the timeout arm), negotiate, set_event_filter (error logged), get_state, record session file/settled under lock, interrupted computation, continue_cut_turn, a second lock block marking ready and persisting, log, spawn diagnostics. Four separate `lock(&self.0.state).entries.get_mut(session).filter(|e| e.id == entry_id)` lookups.
- **Verification**: handshake_steps (rpc/supervisor/child.rs:695-790) repeats `lock(&state).entries.get_mut(session).filter(|e| e.id == entry_id)` three times (timeout arm, session-file record, mark-ready; the mark-ready filter also adds `child.is_some()`), not four. A small `with_entry` helper or `record_state` extraction is behaviour-preserving, but the gain is minor and the function is a linear start-up sequence.
- **Impact**: Same `entry.id == entry_id` lookup is copy-pasted per phase; the resume/interrupted decision is buried in the middle of start-up sequencing.
- **Refactor direction**: Extract `await_ready`, `record_state(session, entry_id, &state)` and `mark_ready(session, entry_id)`; give the entry lookup one helper (`with_entry(session, entry_id, |e| ..)`).
- **Severity & priority**: low (reported low), priority 22, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-complex-rustlib-2

- **Category**: Appropriate complexity
- **Pattern**: High parameter count with a data clump (ts, kind, detail, source)
- **Location**: crates/overlord-core/src/ticket_history.rs: slot_event_entry (7 params), merge_event_entry (6), review_entry (6)
- **Evidence**: slot_event_entry(ts, kind, detail, slot_no, repo, pr, source) and merge_event_entry(ts, kind, detail, repo, pr, source) share the merge_event row clump (ts, kind, detail, source) and are fed straight from DB row columns at crates/overlord-db/src/history.rs:214 and crates/overlord/src/merge/slots/rows.rs:477; adjacent same-typed &str (kind, detail, repo) make argument swaps compile silently.
- **Verification**: ticket_history.rs:251 merge_event_entry (6 params), :293 slot_event_entry (7) and :389 review_entry (6) still take adjacent &str positionals (kind, detail, repo). Round 4 marked this partly fixed and kept signatures because callers (merge/slots/rows.rs, overlord-db history.rs) belong to other packages, but none of those files is off-limits now. Transposition risk is real but not a live bug; downgraded to low.
- **Impact**: Positional call sites with three &str in a row are easy to transpose; callers and tests (src/tests/ticket_history.rs) repeat the clump.
- **Refactor direction**: Introduce a `MergeEventRow<'a> { ts, kind, detail, source }` (or reuse the merge_event row type) and pass it with the slot/pull identifiers.
- **Severity & priority**: low (reported medium), priority 22, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-arch-api-2

- **Category**: Architecture coherence
- **Pattern**: Domain type defined in an HTTP route module and imported by the daemon's composition root; duplicates the owner's alias
- **Location**: crates/overlord/src/api/routes/panel/mod.rs: FootprintRunning (l.39-40), PanelSeams.footprint_running (l.46); importers daemon/compose.rs:94,340 and daemon/mod.rs:297; owner footprint/ranked_for.rs:20-21 (pub type Running)
- **Evidence**: api/routes/panel/mod.rs:40 declares `pub type FootprintRunning = Arc<dyn Fn(&str) -> bool + Send + Sync>` with the same doc meaning as footprint/ranked_for.rs:21 `pub type Running` ('Whether an analysis of repo runs now'). footprint/runner.rs:74 running_fn spells the raw type a third time. daemon/compose.rs (loops, l.336-341) and daemon/mod.rs:297 name the type through `crate::api::routes::panel::FootprintRunning`, and processes.rs:56-70 feeds it straight into DoorOptions.running (a footprint::ranked_for::Running).
- **Verification**: api/routes/panel/mod.rs:40 FootprintRunning is structurally identical to footprint/ranked_for.rs:21 Running, and runner.rs:74 spells the raw type a third time. Real duplication, but removing the alias requires editing api/mod.rs:363 and daemon/mod.rs:297, both off-limits, so a complete fix cannot be made now.
- **Impact**: The daemon composition root depends on an HTTP route module for a footprint-runner concept; the footprint subsystem's view of 'running' is defined in two places that only agree structurally, so a signature change in footprint (e.g. taking the workspace key, as Want does) must be repeated in the route module and both daemon files.
- **Refactor direction**: Delete FootprintRunning; type PanelSeams.footprint_running, daemon/compose.rs loops and daemon/mod.rs with crate::footprint::ranked_for::Running, and have Runner::running_fn return that alias.
- **Severity & priority**: low (reported low), priority 20, confidence 0.85, fixable safely: no
- **Status**: open

### r5-arch-rustlib-4

- **Category**: Architecture coherence
- **Pattern**: Misplaced ownership: the binary's per-thread log routing lives in the shared core crate, reached through a re-export alias (residual of r4-arch-rustlib-1, whose direction was overlord::telemetry)
- **Location**: crates/overlord-core/src/log_sink.rs (whole module); crates/overlord-core/src/state.rs:4-5,11 (pub use crate::log_sink::{LogSink, log_sink, set_log_sink}); crates/overlord-core/src/lib.rs:19
- **Evidence**: log_sink.rs's own doc says 'The subscriber (`overlord::telemetry::subscriber`) reads the sink'. Round 4's evidence lists its only users as the overlord binary (cli/mod.rs, telemetry/subscriber.rs, telemetry/otel.rs), and no core or db code uses it. Round 4 moved it out of state.rs into a new core module instead of overlord::telemetry, then re-exported it from state. rg finds 0 importers of `overlord_core::log_sink` (callers still go through `state::`), so one concept now has two paths and the new module has no direct user.
- **Verification**: core/src/log_sink.rs is used only via the state.rs:11 re-export, by overlord cli/mod.rs:55, telemetry/otel.rs:35 and telemetry/subscriber.rs:17; no core code uses it and nothing imports overlord_core::log_sink. Moving it to overlord::telemetry (or just importing from core::log_sink) touches only non-off-limits files and preserves behaviour.
- **Impact**: Core stays coupled to the binary's telemetry design. A reader who finds core::log_sink cannot tell that it is the binary's and that every caller reaches it through the `state` alias.
- **Refactor direction**: Move LogSink/set_log_sink/log_sink into overlord::telemetry (their only consumer), point the binary's imports there, and delete core::log_sink along with its re-export in state.rs.
- **Severity & priority**: low (reported low), priority 20, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-clarity-api-5

- **Category**: Code clarity
- **Pattern**: Same type name, different concepts: `Caller`
- **Location**: crates/overlord/src/api/http.rs:53-60 (struct Caller { ip, project, from_web_session })
- **Evidence**: api::http::Caller is where an action came from (peer address, the workspace from the query, whether a web session sent it). crate::caller::Caller (caller.rs:40) is the caller's identity (env, principal). plugins::api::Caller (plugins/api.rs:178) and vigie::client::Caller (vigie/client.rs:19) are two more types with the same name. api/actions.rs reads `caller.project` from the http one, while cli and approvals code take the identity one.
- **Verification**: api::http::Caller (http.rs:53-60) shares its name with caller::Caller, plugins::api::Caller and vigie::client::Caller; in api/ it is used only by actions.rs and http.rs, so renaming to ActionOrigin is a small local, behaviour-preserving change. Impact is naming clarity only.
- **Impact**: Four `Caller` types cover different data. In api/, where both the http and the crate-level identity type are reachable, the name doesn't say which fields to expect.
- **Refactor direction**: Rename the http struct after what it holds (e.g. `ActionOrigin`), which also separates it from the crate-level identity type.
- **Severity & priority**: low (reported low), priority 20, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-clarity-node-3

- **Category**: Code clarity
- **Pattern**: Magic number repeated
- **Location**: crates/overlord/src/upgrade/run.rs: health_commit (511) and vigie_version (900)
- **Evidence**: Both use `Some(Duration::from_secs(5))` as the probe timeout inline.
- **Verification**: upgrade/run.rs:511 and :900 both inline Some(Duration::from_secs(5)) as probe timeout. A shared const is trivial and safe.
- **Impact**: Probe timeout is an unnamed policy value duplicated; changing one leaves the other.
- **Refactor direction**: Name a PROBE_TIMEOUT const used by both.
- **Severity & priority**: low (reported low), priority 20, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-clarity-node-4

- **Category**: Code clarity
- **Pattern**: Magic numbers in logic
- **Location**: crates/overlord/src/browser/mux.rs:860 (start_cast); browser/http.rs:130; browser/gateway.rs:88
- **Evidence**: Screencast params `quality: 70, maxWidth: 1440, maxHeight: 900`, `max_message_size(64 * 1024 * 1024)` and `mpsc::channel(4096)` are inline literals with no name or comment of why.
- **Verification**: Literals exist: mux.rs:860 (quality 70, 1440x900), http.rs:130 max_message_size(64*1024*1024), gateway.rs:88 channel(4096). Note gateway.rs:17 and host.rs:34 already have a named MAX_FRAME (same value), so the http.rs literal could reuse a const. Naming them is behaviour-preserving.
- **Impact**: Tuning values and limits cannot be found or justified without reading logic.
- **Refactor direction**: Extract named consts with a why-comment (SCREENCAST_QUALITY, MAX_WS_MESSAGE_BYTES, EVENT_QUEUE_LEN).
- **Severity & priority**: low (reported low), priority 20, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-clarity-rustlib-4

- **Category**: Code clarity
- **Pattern**: Repeated unnamed buffer size and backoff bounds
- **Location**: crates/overlord-core/src/exec.rs:389 (capture) and :687; :576 and :591 (run poll loop)
- **Evidence**: `let mut chunk = [0_u8; 8192];` is written twice; the child-wait poll starts at `Duration::from_millis(1)` and caps at `Duration::from_millis(10)` as inline literals, while the file names its other timings (`RUN_TIMEOUT`, `KILL_GRACE`, `DRAIN_GRACE`).
- **Verification**: exec.rs:389 and :687 both declare [0_u8; 8192]; the poll backoff at :576/:591 uses inline 1ms/10ms literals beside named RUN_TIMEOUT/KILL_GRACE/DRAIN_GRACE (:433). Pure constant extraction, behaviour-preserving.
- **Impact**: Minor: the two read loops can drift apart, and the poll bounds carry no stated reason.
- **Refactor direction**: Introduce `READ_CHUNK: usize = 8192` and `POLL_FIRST`/`POLL_MAX` constants next to KILL_GRACE/DRAIN_GRACE.
- **Severity & priority**: low (reported low), priority 20, confidence 0.85, fixable safely: yes
- **Status**: open

### r5-complex-node-3

- **Category**: Appropriate complexity
- **Pattern**: Long function with sequential guard phases and nested match for early-return errors
- **Location**: crates/overlord/src/browser/mux.rs: Mux::client (lines 461-540)
- **Evidence**: ~80 lines, CC~17: early queueing, refusal, tab resolution through a nested `match &session_id { Some(sid) => match self.children.get(sid) { Some(..) if .. => .., _ => return vec![error_to(..)] } None => .. }` (depth 3 inside a let), foreign_param check, createTarget queueing, then dispatch tail handed on to client_reply with 6 args (conn, msg, id, session_id, method, target).
- **Verification**: browser/mux.rs:461-540 Mux::client has three `return vec![Self::error_to(conn,&id,session_id.as_deref(),..)]` copies (not four) and a nested session_id/children match; extracting `resolve_tab` is feasible. Modest benefit; the 6-arg client_reply is a minor extra point. Not a BUG.
- **Impact**: Moderate: each phase repeats `return vec![Self::error_to(conn, &id, session_id.as_deref(), ..)]` four times; adding a check means another copy.
- **Refactor direction**: Extract `resolve_tab(conn, session_id, params) -> Result<Option<String>, String>` and a local `reject(why)` closure/helper; the Pending::Client variant already carries the tuple that client_reply takes as 6 parameters: pass a struct.
- **Severity & priority**: low (reported low), priority 20, confidence 0.65, fixable safely: yes
- **Status**: open

### r5-complex-rustlib-1

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing abstraction levels (spawn, stdin writer, pipe readers, select loop, shutdown)
- **Location**: crates/overlord-core/src/exec.rs: RealExec::run_async (lines ~603-672)
- **Evidence**: One 68-line async block: spawns the child, builds a stdin writer future, two pipe readers, a manual tokio::select! state machine with three open/closed booleans (writing, out_open, err_open) plus status, a break condition checked before and after the select, then reaps and classifies. Nesting reaches 5 levels (async move > block > loop > select arms > match).
- **Verification**: exec.rs run_async (~l.603-672) really is one async block mixing spawn, an inline stdin `write` future, pipe readers, a select loop with three open flags and final classification. Round 4 only declined the sync/async duplication (different finding), not this one. Extraction is feasible but the pinned futures borrow out/err/answered, so a pump fn needs care; pure readability gain.
- **Impact**: The pump loop cannot be tested or reasoned about apart from process spawning; every change to stdin_until or the stop protocol touches the whole body.
- **Refactor direction**: Extract the stdin write future into a named fn (mirror read_into) and the pump loop into `async fn pump(child, stopping, call, ...) -> Result<(status,out,err),Ran>`; run_async keeps spawn + final classification.
- **Severity & priority**: low (reported low), priority 20, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-state-api-2

- **Category**: State management
- **Pattern**: Mutable globals chained by call order (getter that initializes; set-once static read through a side channel)
- **Location**: crates/overlord/src/isolation/mod.rs: static DAEMON (l.63), daemon_isolation (l.67-71), daemon_spawner (l.75-77), credential_run_as (l.81-96), hosting_parts (l.102-119); crates/overlord/src/isolation/session.rs: static SPAWNER (l.28), boot (l.41-46), spawner_ready (l.116-121), Isolation::for_daemon (l.170-195)
- **Evidence**: DAEMON is initialised by whichever of hosting_parts (rpc/hosting.rs:97) or credential_run_as (cli/credential.rs:512) calls daemon_isolation first, with that caller's `env` and exe; later callers' arguments are silently ignored. for_daemon in turn reads the other global SPAWNER through the no-argument spawner_ready(), which only boot("daemon") (main.rs:16) sets, from Env::process() rather than the env passed. So in a process that did not go through boot("daemon") (a CLI `credential run` with OVERLORD_SESSION_USERS set) the getter builds and caches an Isolation whose ready is Err("no spawner was started at overlordd's boot"), and vault/run.rs:195 daemon_spawner() then refuses. Previously reported (r3-state-api-1, r4-state-api-1, deferred: own ticket); still present.
- **Verification**: isolation/mod.rs:63-71 DAEMON get_or_init ignores later callers' env/exe, and session.rs:116-121 spawner_ready reads the set-once SPAWNER written only by boot("daemon") (session.rs:41-46); the call-order coupling is real and was already deferred in r3/r4. The claimed failing path (a CLI `credential run` outside boot("daemon")) is not traced: credential_run_as is invoked from the verb handler (cli/credential.rs:512) inside the daemon, so no concrete BUG; medium is overstated. A proper fix moves construction to the composition root across rpc/hosting.rs, cli/credential.rs and vault/run.rs with signature changes, not a safe local change.
- **Impact**: Correctness depends on call order across modules (boot before any isolation lookup, hosting before credentials); the functions' signatures take an env they may ignore, and tests cannot run two isolation configs in one process.
- **Refactor direction**: Build the Isolation once in the daemon's composition root (after boot started the spawner, passing the spawner result in) and hand Arc<Isolation> to the session host and the credential verb through their deps; make daemon_isolation a plain read or remove it.
- **Severity & priority**: low (reported medium), priority 20, confidence 0.75, fixable safely: no
- **Status**: open

### r5-state-node-3

- **Category**: State management
- **Pattern**: Index entry never removed
- **Location**: crates/overlord/src/browser/mux.rs: Mux.contexts (insert at ~751, no remove)
- **Evidence**: grep shows contexts only inserted (Target.createBrowserContext) and read; there is no handling of Target.disposeBrowserContext or browserContextDestroyed, unlike targets, which move to the bounded `gone` queue.
- **Verification**: mux.rs:749-752 inserts into contexts on Target.createBrowserContext; grep finds no remove and no handling of disposeBrowserContext/browserContextDestroyed, so entries live for the upstream connection. Growth is tiny (one string pair per context); a disposed context's ID is never reused by Chrome, so impact is minor leak, arguably a small BUG (unbounded growth). Fix: remove on successful Target.disposeBrowserContext result.
- **Impact**: Disposed contexts stay in the owner map for the whole upstream connection; the growth is small but unbounded, and the stale ownership entry is never reconciled with Chrome's state.
- **Refactor direction**: Remove the entry when disposeBrowserContext succeeds or on the browserContextDestroyed event.
- **Severity & priority**: low (reported low), priority 20, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-state-orch-2

- **Category**: State management
- **Pattern**: Unbounded long-lived in-memory map
- **Location**: crates/overlord/src/swarm/pr_facts.rs PrMemory / refresh_due_prs (l.55, 443-480, 681)
- **Evidence**: PrsPass.memory is a HashMap keyed (workspace, slug) held 'for the daemon's life'; the only writes are memory.insert (l.467, 683); nothing ever removes an entry, including for tickets deleted or whose workspace was removed.
- **Verification**: swarm/pr_facts.rs:467,683 only insert into PrMemory and never remove entries, so it grows with every ticket seen over the daemon's life; due_tickets (l.487-495) looks up by (workspace, slug), so a recreated slug could inherit closed_done. The growth is tiny and slug reuse is speculative. A retain on candidates is feasible but needs care to keep the closed-ticket skip behaviour, since candidates may exclude settled closed tickets.
- **Impact**: Grows by one entry per ticket ever read for the daemon's uptime; small per entry, but the pass never forgets a deleted ticket and a recreated slug in the same workspace inherits the old 'closed and settled' state, so due_tickets (closed_done) may skip its first read.
- **Refactor direction**: Retain only the keys candidates() returned this round (memory.retain) or key the memory by ticket id rather than slug.
- **Severity & priority**: low (reported low), priority 20, confidence 0.7, fixable safely: no
- **Status**: open

### r5-clarity-daemon-4

- **Category**: Code clarity
- **Pattern**: Misleading types: a whole count of failed reads carried as f64 with float equality
- **Location**: crates/overlord/src/watch429/pass.rs:43 (MAC_FAILURES), :159-164 (number), :181 (mac_state), :241-262 (record_mac_failure)
- **Evidence**: `pub const MAC_FAILURES: f64 = 3.0`; `fn record_mac_failure(..., failures: f64, ...) -> Result<f64, Error> { let n = failures + 1.0; ... #[allow(clippy::float_cmp, reason = "a count of whole failures, compared as TS compares it")] if n == 1.0 || n == MAC_FAILURES`; `mac_state(0.0, String::new())`; the cursor is parsed with `parse::<f64>()`.
- **Verification**: watch429/pass.rs:43 MAC_FAILURES: f64 = 3.0 and record_mac_failure(failures: f64) compare with == under a float_cmp allow; the count is a whole number. The 'non-integer stored value skips the log' claim is only theoretical (the cursor is written by this code). MAC_FAILURES/record_mac_failure/mac_state are not used outside pass.rs, so a u32 change is local, though parse behaviour of stored text (e.g. "2.0") must be preserved to stay behaviour-preserving.
- **Impact**: The type says 'measurement' where the domain is 'count'; it forces a float_cmp allow and a justification that points to a removed TypeScript implementation, and a stored non-integer (e.g. "2.5") would never equal MAC_FAILURES, so the threshold log is skipped.
- **Refactor direction**: Store and parse the failure count as u32 (js_number only for the cursor text if the format must stay), make MAC_FAILURES a u32 and drop the float_cmp allow.
- **Severity & priority**: low (reported low), priority 18, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-clarity-orch-5

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: one flag under two names, and a flag name shadowing a name value
- **Location**: crates/overlord/src/swarm/launch.rs:31 Starting.main vs :87,112,136 main_session; :113-115 fixed_for `main_session: bool` then `let main = main_name(..)`; swarm/rebrief.rs:41 and reconcile.rs:645 `main: bool`
- **Evidence**: The 'this session is its workspace's main session' boolean is `main` in Starting, RebriefTarget and FailedSession but `main_session` in render_session_prompt, fixed_for and the launch function; in fixed_for the same scope then binds `main` to the main session's *name* string (main_name). `main` therefore means a bool in one place and a String in the next.
- **Verification**: swarm/launch.rs uses `main: bool` in Starting (l.31) but `main_session: bool` in fixed_for/launch (l.87,112), and fixed_for line 115 binds `main` to the main session's name string, so the same word means bool and String; rebrief.rs/reconcile.rs also use `main: bool`. Pure local renames, not off-limits; cosmetic only.
- **Impact**: Low: easy to pass the wrong thing when threading the value between these layers; a grep for either spelling misses half the uses.
- **Refactor direction**: Use one name for the flag (e.g. is_main_session) everywhere and rename the string local to main_name.
- **Severity & priority**: low (reported low), priority 18, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-clarity-rustlib-6

- **Category**: Code clarity
- **Pattern**: Cryptic single-letter names for domain values
- **Location**: crates/overlord-db/src/state/fold.rs:79 (evolve), :67-75 (min_row)
- **Evidence**: `pub(crate) fn evolve(s: Option<&EntityState>, f: &Fact)` with `Some(s) => s.clone()` shadowing and `Body::Upgrade(b)`; min_row uses `sa`/`sb`; to_value/from_value use `m`, `u`, `v`. The rest of the crate names the same things `state`, `fact`, `body`.
- **Verification**: fold.rs:67-75 min_row uses sa/sb and fold.rs:79 evolve takes `s`/`f` with `Some(s) => s.clone()` and `Body::Upgrade(b)` (line ~99), as cited; file is not off-limits. Functions are short and doc-commented so impact is small, but a local rename to state/fact/upgrade_body is behaviour-preserving and trivial.
- **Impact**: The fold is the projector's core; one-letter names make its data flow harder to follow than the surrounding code.
- **Refactor direction**: Rename to `state`, `fact`, `upgrade_body`, `a_text`/`b_text` (or `current_json`/`candidate_json`).
- **Severity & priority**: low (reported low), priority 18, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-api-2

- **Category**: Appropriate complexity
- **Pattern**: Long async function interleaving lock scopes, network requests and early-return error cleanup
- **Location**: crates/overlord/src/rpc/supervisor/mod.rs: Supervisor::watch (lines ~1301-1405)
- **Evidence**: ~105 lines. Three separate `self.lock()` critical sections around two awaited requests (set_event_filter, get_state); first-watcher vs lingering-tail branching, a failure branch that resets watchers under a re-taken lock keyed by (entry_id, tail_id), then two `let ... else`/`_ =>` early returns that each rebuild `WatchStream::new(rx, Box::new(guard))`, then Hello frame + replay + live flip. Mixes registration, filter enabling, state recording and replay at different abstraction levels.
- **Verification**: Supervisor::watch (rpc/supervisor/mod.rs:1301-1405) is about 105 lines with three lock sections and two awaited requests, and two duplicated `WatchStream::new(rx, Box::new(guard))` returns (1389, 1396). The re-check of entry_id/tail_id/watcher after each await is deliberate and documented in comments, and splitting would have to move the guard, rx and a held MutexGuard across helpers, so a behaviour-preserving split is risky for little gain. Only the duplicated early-return is cheaply removable.
- **Impact**: The ordering invariants (tail_id/entry_id re-check after every await) are implicit in one body; a change to any phase has to re-prove the others, and the duplicate stream-return arms invite divergence.
- **Refactor direction**: Split into `join_tail` (first lock section returning ids/first), `enable_full_stream` (filter request + failure reset) and `replay_to` (final section building Hello + replay), with the stream construction once at the end.
- **Severity & priority**: low (reported medium), priority 18, confidence 0.6, fixable safely: no
- **Status**: open

### r5-complex-daemon-6

- **Category**: Appropriate complexity
- **Pattern**: High parameter count with a recurring clump (scope, name)
- **Location**: crates/overlord/src/secrets/store.rs SecretStore::write (l.273, 7 params incl. self), put (l.332, 7 params); crates/overlord/src/secrets/self_service.rs authorize (l.118, 7), record (l.277, 7), apply_in_tx (l.432, 7)
- **Evidence**: Five functions take 7 parameters each. (Scope, name) travels together through all of them, yet record and apply_in_tx pack it as a tuple `target: (Scope, &str)` while authorize, write and put take two separate parameters, and record further packs `outcome: (&str,&str)` as a tuple; ts/by/authorized_by are also a recurring group (secrets/store.rs already has a Journal{ts,by} struct that self_service does not use).
- **Verification**: Counts hold: secrets/store.rs:273 write and :332 put (self+6), self_service.rs authorize :118, record :277, apply_in_tx :432 (7 each). (scope,name) is a tuple in record/apply_in_tx and write_on (store.rs:299) but separate params in authorize/write/put; Journal{ts,by} exists (store.rs:181) and is not used in self_service. Files not off-limits; refactor is behaviour-preserving but the 7 count is at clippy's limit, so benefit is modest.
- **Impact**: Three conventions for one concept in one module; adding a column to the audit row means editing every 7-argument call chain, and positional ts/by/authorized_by &str arguments are easy to swap.
- **Refactor direction**: Introduce one `SecretKey<'a>{scope,name}` and reuse Journal{ts,by} (plus authorized_by) in self_service so each function takes at most 4-5 arguments.
- **Severity & priority**: low (reported low), priority 18, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-complex-rustlib-4

- **Category**: Appropriate complexity
- **Pattern**: Long function interleaving two passes with inline field-by-field construction
- **Location**: crates/overlord-core/src/prompt_layer.rs: apply (~lines 226-292)
- **Evidence**: 66 lines: pass 1 merges each shipped rule with its layer row via four separate row.and_then(...).unwrap_or_else chains; pass 2 handles layer-only rules with a tuple match on (place, origin, base_after); both build Placed/Rule inline then enqueue, then order_by_anchor.
- **Verification**: prompt_layer.rs apply (l.226-292) has the two passes with the row.and_then(...).unwrap_or_else merge inline for when/body/examples and a tuple match for layer-only places, as described. Helper extraction (shipped rule merge, own-rule place) is behaviour-preserving and local. Pure readability.
- **Impact**: The override-merge rule for a shipped rule and the placement rule for a workspace rule are only visible by reading the whole body; both cannot be unit-tested without a full Layer.
- **Refactor direction**: Extract `shipped_rule_with_row(s, row) -> Placed` and `own_rule_place(row) -> Place` helpers; apply keeps the two loops.
- **Severity & priority**: low (reported low), priority 18, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-state-node-2

- **Category**: State management
- **Pattern**: Process-global mutable flag injected through deps
- **Location**: crates/overlord/src/upgrade/advise.rs: static CHECKED_SINCE_START, AdviseDeps::of (line ~175)
- **Evidence**: A LazyLock<Arc<AtomicBool>> static is cloned into AdviseDeps.checked, so the field looks injectable but production state lives in a global; latest_release (lines ~194-198) loads and stores it.
- **Verification**: advise.rs:98-100 static CHECKED_SINCE_START is cloned into AdviseDeps.checked at :175, so the 'injectable' field is backed by a global; the doc says 'this process', so it is intentional, but tests building two AdviseDeps share it. Moving creation to the daemon's job builder is behaviour-preserving, not a BUG.
- **Impact**: Two AdviseDeps built in one process share 'asked GitHub already' state without the field showing it, so the first-pass-always-asks rule holds only once per process.
- **Refactor direction**: Create the AtomicBool once where the daemon builds its upgrade job and pass it into AdviseDeps::of; remove the static.
- **Severity & priority**: low (reported low), priority 18, confidence 0.6, fixable safely: yes
- **Status**: open

### r5-arch-daemon-4

- **Category**: Architecture coherence
- **Pattern**: Domain subsystems depend on the daemon runtime module (circular daemon <-> domain)
- **Location**: crates/overlord/src/daemon/boot.rs (Pass, Restore, OpenSwarm), daemon/events.rs (publish, DaemonEvent), daemon/mod.rs (Loop, Stop), daemon/loops.rs (hostname:24, consumer_name:32); users: ci_main, mcp_auth, mimic, orchestrator, pins_pass, prompts, reviewer, vigie, watch429, telemetry/otel.rs:566, jobs/queue.rs:395, processes/loop_.rs:19, watcher/loop_.rs:16-17
- **Evidence**: Pass/Loop/Stop/events::publish are abstractions that every feature implements or calls, yet they live in daemon/ which also imports each of those features in compose.rs; a dependency scan shows daemon<->{jobs,mcp_auth,merge,mimic,node,processes,prompts,reviewer,swarm,telemetry,upgrade,vigie,watch429,watcher} cycles. hostname() (a rustix uname wrapper) is owned by daemon::loops yet used by telemetry and the jobs queue docs.
- **Verification**: Pass/Restore/Loop/Stop/events live in daemon/ (daemon/mod.rs, boot.rs, events.rs, loops.rs:24 hostname) and are imported by many features while compose.rs imports those features. Fix means moving contracts out of daemon/mod.rs, which is off-limits, and touching many modules; a wide refactor with no concrete failure.
- **Impact**: No feature can be built or tested without the composition root's module; the plug-in contract and the composition root share one module.
- **Refactor direction**: Move the plug-in contracts (Pass, Restore, Loop, Stop, DaemonEvent/publish, hostname) to a small leaf module (e.g. crate::runtime) that daemon/ and features both import; keep compose.rs as the only consumer of features.
- **Severity & priority**: low (reported medium), priority 15, confidence 0.7, fixable safely: no
- **Status**: open

### r5-arch-rustlib-5

- **Category**: Architecture coherence
- **Pattern**: Two import paths for one concept: round 4 moved the time helpers to core::time but every caller still imports them through core::state re-exports (residual of r4-arch-rustlib-1)
- **Location**: crates/overlord-core/src/state.rs:4-5,12 (pub use crate::time::{TZ, hhmm, iso, iso_millis, parse_ts, timestamp}); crates/overlord-core/src/time.rs
- **Evidence**: rg finds 0 importers of overlord_core::time or crate::time:: outside state.rs, while 63 files import timestamp/iso/hhmm/parse_ts/iso_millis/log_sink items via `state::`. The state.rs module doc still presents them as where callers import them, so the split module is not what callers use and state keeps naming time formatting among its concerns.
- **Verification**: state.rs:12 re-exports crate::time items and no file imports overlord_core::time; ~80 files import them via state::. At least one off-limits file (e.g. one importing overlord_core::state::iso) is among them, so deleting the re-export and migrating all importers cannot be done without touching off-limits files; pure churn of low value.
- **Impact**: A reader looking for time formatting or its owner finds two paths, and a change to time.rs shows no dependents in a reference search for the module. The god-module split of state.rs is only half done: state still re-exports unrelated concerns.
- **Refactor direction**: Migrate the importers to overlord_core::time (and the log sink to its new home), then delete the pub use lines from state.rs. state.rs keeps StateDir, refuse_live and the secret-file table.
- **Severity & priority**: low (reported low), priority 15, confidence 0.8, fixable safely: no
- **Status**: open

### r5-clarity-daemon-5

- **Category**: Code clarity
- **Pattern**: Misleading docs: items defined by their removed TypeScript ancestor (round-1 clarity-rustlib-3 / r3-clarity-rustlib-3 pattern, still present in the daemon slice)
- **Location**: crates/overlord/src/vocab.rs:1, :213; crates/overlord/src/backup/mod.rs:38; crates/overlord/src/backup/naming.rs:89; crates/overlord/src/backup/seal.rs:38; crates/overlord/src/backup/transport.rs:41; crates/overlord/src/cron/scheduler.rs:2, :23, :244; crates/overlord/src/model/reply.rs:10; crates/overlord/src/hindsight/hooks.rs:93; crates/overlord/src/hindsight/bank.rs:9; crates/overlord/src/doctor/host.rs:269; crates/overlord/src/watch429/pass.rs:256; crates/overlord/src/processes/pass.rs:80, …
- **Evidence**: e.g. vocab.rs:1 `The vocabulary and the role titles (TS's \`roleTitle\`)`; cron/scheduler.rs:2 `[CronScheduler] (TS's \`upsertJob\`, \`removeJob\` and \`tick\`)`; model/reply.rs:10 `(TS \`ModelFailed\`)`; backup/naming.rs:89 `(TS \`newestFirst\`)`; processes/pass.rs:80 `in TS's key order`. `git ls-files` holds no daemon TypeScript outside web/, packages/ and docs/research, so every such reference names code a reader cannot open. ~260 \bTS\b mentions across ~100 files in crates/overlord/src (part in tests).
- **Verification**: vocab.rs:1 and cron/scheduler.rs:2 cite 'TS's roleTitle/upsertJob' etc.; about 186 \bTS\b hits in crates/overlord/src point to code that no longer exists. Comment-only rewrite is behaviour-preserving, but off-limits files (config/, daemon/mod.rs, lavish/{mod,service,shows}.rs, watch429/sources.rs, node/*) must be skipped and the rewrite is large and low-value.
- **Impact**: Comments meant to give the why define behaviour by pointing at sources that no longer exist; key orders, comparison semantics and error kinds are justified as 'as TS did' instead of by the current contract.
- **Refactor direction**: Rewrite each reference to state the contract itself (the order, the rule, the reason) and drop the TS name; do it per module so the off-limits files (config/, daemon/mod.rs, lavish/{mod,service,shows}.rs, watch429/sources.rs) wait for their PRs.
- **Severity & priority**: low (reported low), priority 15, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-clarity-node-5

- **Category**: Code clarity
- **Pattern**: Magic number: seconds per hour/minute scattered
- **Location**: crates/overlord/src/vault/template.rs:23-26 (parse_duration); crates/overlord/src/node/node_vault.rs:233 (duration_text)
- **Evidence**: parse_duration uses bare `(hours, 3600)`/`(minutes, 60)`; duration_text uses `seconds / 3600, seconds % 3600 / 60`, the inverse conversion in another module.
- **Verification**: vault/template.rs:23-26 uses bare 3600/60 and node/node_vault.rs:233 uses /3600 and %3600/60 for the inverse; node_vault.rs itself is not off-limits (only node_vault/ subfiles). Shared consts are a safe tiny change, though minor value.
- **Impact**: The two halves of one conversion share no named constants.
- **Refactor direction**: Name SECS_PER_HOUR/SECS_PER_MINUTE once in vault::template and reuse.
- **Severity & priority**: low (reported low), priority 15, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-clarity-web-4

- **Category**: Code clarity
- **Pattern**: Magic ratios in drawing code
- **Location**: web/src/features/chat/navigator/looks.ts blocks() (≈lines 233-256) and code() (`Math.max(h, 4)`)
- **Evidence**: Bare literals 0.3 (user indent), 0.75 (update width), alpha 0.7/0.2/0.65, radius cap 2, min height 2/4, gap 1, whereas the hash constants just above are all named and documented.
- **Verification**: looks.ts blocks()/code() use bare 0.3, 0.75, 0.7, 0.2, 0.65, min(2,..), max(2,..), gap 1 (lines 238-255) and Math.max(h, 4) at 228, while hash constants above are named. Naming them is safe, though the claim that a shared table is needed is overstated since the two looks intentionally differ.
- **Impact**: The look is tuned by editing unexplained numbers; the same alphas/min heights are not shared between the two looks.
- **Refactor direction**: Introduce a named style table (USER_INDENT, UPDATE_WIDTH, ALPHA_BY_KIND, MIN_BLOCK_HEIGHT, CORNER_RADIUS, BLOCK_GAP) used by both looks.
- **Severity & priority**: low (reported low), priority 15, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-clarity-web-5

- **Category**: Code clarity
- **Pattern**: Magic threshold / cryptic single-letter names
- **Location**: web/src/components/ImageViewer.tsx:241-247 doubled()
- **Evidence**: `const z = zoom.current` and `scale > 1.01` — the 1.01 means "not at fit" but is unnamed; `z` stands for the zoom controller.
- **Verification**: ImageViewer.tsx doubled() uses `const z = zoom.current` and an unnamed `scale > 1.01` (≈line 247). Renaming and naming the epsilon is behaviour-preserving.
- **Impact**: Reader must infer the tolerance and what z is.
- **Refactor direction**: Rename z→zoomView and add `const FIT_EPSILON = 1.01` (or an isFitted(scale) helper).
- **Severity & priority**: low (reported low), priority 15, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-complex-api-7

- **Category**: Appropriate complexity
- **Pattern**: Parameter lists over the threshold (data clumps)
- **Location**: crates/overlord/src/cli/mod.rs: run_leaf (7 params); cli/subject.rs: declare (7); cli/secret.rs: import_secrets (7); guard/facts.rs: slot (7)
- **Evidence**: run_leaf(root, leaf, args, call, width, out, err); declare(ctx, db, key, slug, session, live, app) where ctx already carries exec/env and key/db travel together in Keyed elsewhere; import_secrets(db, env, exec, scope, file, overwrite, now) with a bool flag.
- **Verification**: run_leaf (cli/mod.rs:668, 7 params incl. out/err), subject.rs declare (l.254, 7 with key/slug/session as &str) and secret.rs import_secrets (l.452, 7 with an overwrite bool) exist as cited. The guard/facts.rs slot is a #[cfg(test)] helper (facts.rs:345+), so that part is invalid. All are at, not over, clippy's limit of 7, and the swap risk is modest, so the fix (Streams struct, ImportRequest) is a low-value signature churn touching many callers; only fixable if scoped to the three production functions.
- **Impact**: Positional bools and same-typed &str (key, slug, session) are easy to swap without a compile error.
- **Refactor direction**: Group (out, err) as a `Streams` struct, pass `Keyed` into declare instead of ctx+db+key, and give import_secrets an `ImportRequest { scope, file, overwrite }`.
- **Severity & priority**: low (reported low), priority 15, confidence 0.6, fixable safely: yes
- **Status**: open

### r5-complex-node-6

- **Category**: Appropriate complexity
- **Pattern**: High parameter count, related values travelling together
- **Location**: crates/overlord/src/node/move.rs: back (line ~960); crates/overlord/src/vault/run.rs: start/start_as (lines 143, 188; two cfg variants)
- **Evidence**: `back(deps, session, from, replica, file, e, taken)` takes 7 parameters, `(session, from, replica, file)` are passed identically to `start(deps, session, from, replica, file)` called inside it; `taken: Option<(&Place, Option<lease::Lease>)>` is a nested tuple option. `start`/`start_as` take (argv, vars, cwd, stdin, run_as) = 5 parameters, duplicated in the non-Linux stub with every parameter underscore-prefixed; `run` builds argv/vars/cwd right before from the same `Run`.
- **Verification**: move.rs:960 back() takes 7 params (deps, session, from, replica, file, e, taken) with a nested Option<(&Place, Option<Lease>)>, called at move.rs:231,235,238,553,579; (session, from, replica, file) travel together into start() at :990. The vault/run.rs start/start_as part is weak: 5 params, a single call site (run.rs:386), and the non-Linux stub mirrors the signature as expected. Only the move.rs grouping is a modest readability gain; not a BUG, files are not off-limits.
- **Impact**: Positional parameters of the same types (&str, &str, &str) at call sites are easy to transpose; the stub must be kept in lock-step with the real signature.
- **Refactor direction**: A `Placement { session, from, replica, file }` value for move.rs start/back; a `Spawn { argv, vars, cwd, stdin }` struct for vault start/start_as.
- **Severity & priority**: low (reported low), priority 15, confidence 0.6, fixable safely: yes
- **Status**: open

### r5-complex-orch-4

- **Category**: Appropriate complexity
- **Pattern**: Positional parameter lists of 8 suppressed with clippy allow
- **Location**: crates/overlord/src/merge/report_pins.rs: pin_reports, pin_one; merge/facts.rs: save_head_facts; merge/train/lifecycle.rs: attach_in; store/task_links.rs: insert_pending; swarm/waits.rs: probe_targets/settle_group (6-7 without allow)
- **Evidence**: pin_reports and pin_one both take (key, repo, pr, sha, now, ...) = 8 params and carry `#[allow(clippy::too_many_arguments)]`; save_head_facts, attach_in, insert_pending each take 8 positional params (key, repo, pr/slot_no, sha/base, ..., now) with the same allow. The reasons given name the clump itself ('the head's key (repository, pull request, sha)', 'the merge's facts, read once'), i.e. the data clump is known but not a type. Several positional &str/i64 args of the same type adjacent (repo, base, branch / key, repo) are swappable without a compile error.
- **Verification**: #[allow(clippy::too_many_arguments)] with 8 positional params is present at merge/report_pins.rs:173,198, merge/facts.rs:488, merge/train/lifecycle.rs:88 and store/task_links.rs:361 (insert_pending takes key, slug, repo, base, branch as adjacent &str). None is off-limits, but a HeadKey/NewLink struct touches many callers for a low-risk gain.
- **Impact**: Arguments of identical type (&str,&str,&str; i64,i64) can be transposed silently at call sites; the allow hides the lint that would force a struct.
- **Refactor direction**: Introduce a `HeadKey{key,repo,pr,sha}` (and a `NewLink{...}` for insert_pending) value passed by reference, remove the allows.
- **Severity & priority**: low (reported low), priority 15, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-complex-rustlib-3

- **Category**: Appropriate complexity
- **Pattern**: Long if/else-if option parser with 12 branches and a manual index cursor
- **Location**: crates/overlord-core/src/guard/rules/git.rs: parse_push_args (~lines 841-912)
- **Evidence**: 72 lines, 8 mutable locals (dry, del, force, all, tags, recurse_submodules, repo, pos), an else-if chain of 12 arms, and `i += 1` adjustments inside five arms plus the trailing one, so the cursor advance is spread across the chain.
- **Verification**: guard/rules/git.rs parse_push_args (l.841-912) has the long else-if chain with 8 mutable locals and `i += 1` inside several arms plus the trailing one; confirmed by the visible code. It is a security guard parser, so a refactor risks subtle behaviour change; the claimed silent misreading is hypothetical, not a present bug. Low value, moderate risk.
- **Impact**: Adding a push flag requires reasoning about which arms consume a following word; a missed `i += 1` silently misreads the next argument as positional.
- **Refactor direction**: Split flag recognition into a `match` over a small enum returned by a classifier (Flag, TakesValue, Positional) and keep one place that advances the cursor.
- **Severity & priority**: low (reported low), priority 15, confidence 0.7, fixable safely: yes
- **Status**: open

### r5-complex-rustlib-5

- **Category**: Appropriate complexity
- **Pattern**: Repeated inline diff construction inside nested loop
- **Location**: crates/overlord-db/src/state/replay.rs: replay_check (lines 54-121)
- **Evidence**: 68 lines with a loop containing a let-else and three `if` blocks each pushing a ReplayDiff via a local closure, then a second loop for extras; to_value()/columns_value(state) are recomputed in each branch (state.to_value() called up to 3 times per entity).
- **Verification**: db/state/replay.rs replay_check (l.54-121) calls state.to_value() up to 3 times and columns_value(state) twice per entity, and row.state.to_value() twice, exactly as claimed; it is a diagnostic check so cost is negligible. Hoisting values into locals is a trivially safe fix without changing diffs or their order.
- **Impact**: Minor extra work per entity and a body that mixes fold, shadow read, and four comparison kinds.
- **Refactor direction**: Extract `fn diffs_for(id, state, row, newest) -> Vec<ReplayDiff>` computing to_value once; replay_check assembles the report.
- **Severity & priority**: low (reported low), priority 15, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-web-5

- **Category**: Appropriate complexity
- **Pattern**: Large handler factory with inline closures nested four deep
- **Location**: web/src/features/usage/useAccountMoves.tsx: moveOf (lines ~48-100)
- **Evidence**: moveOf returns an object of five inline handlers (onKeyDown, onPointerCancel, onPointerDown, onPointerMove, onPointerUp) of 80 lines total; onPointerMove queries DOM, filters, maps, computes the drop index and writes state inside nesting function > moveOf > handler > branch; ~15 decision points in a hook that also owns a layout effect and drag state.
- **Verification**: useAccountMoves.tsx:50-100 is moveOf returning five inline handlers (onKeyDown at 56, onPointer* at 69-91) over shared drag state. The file is only 104 lines and the function about 50, not the cited 80, so the evidence is overstated. The nesting is shallow and the handlers read acceptably. Splitting key and drag builders gains little. Marginal, a refactor with no BUG.
- **Impact**: Keyboard move and pointer drag are two independent mechanisms sharing one closure scope; neither is testable without rendering the list.
- **Refactor direction**: Split into `keyMove(...)` and `dragMove(...)` pure handler builders taking (ids, drag, setDrag, accounts) and have moveOf merge them.
- **Severity & priority**: low (reported low), priority 15, confidence 0.6, fixable safely: yes
- **Status**: open

### r5-design-daemon-3

- **Category**: Design principle adherence
- **Pattern**: Misplaced shared helper / duplicated logic: the secrets store's private INTEGER-timestamp convention (whole_seconds) is borrowed by ci_main and re-implemented with different rounding in prompts
- **Location**: crates/overlord/src/secrets/store.rs whole_seconds (l.76-88); crates/overlord/src/ci_main/decide.rs l.6, l.69; crates/overlord/src/ci_main/github.rs l.15, l.393; crates/overlord/src/prompts/store.rs whole_seconds (l.225-233)
- **Evidence**: secrets/store.rs documents whole_seconds as 'The convention is this store's, not the db's' (five INTEGER secret columns), yet ci_main/decide.rs and ci_main/github.rs import it from crate::secrets::store to floor commit timestamps, coupling the main-CI watch to the secrets store module. prompts/store.rs defines a second private fn whole_seconds with the same name and signature but `ts as i64` (truncation toward zero) instead of `now.floor() as i64`, each with its own clippy allow.
- **Verification**: ci_main/decide.rs:6 and ci_main/github.rs:15 import whole_seconds (floor, secrets/store.rs:86) from the secrets store, a real misplaced-helper coupling. The prompts/store.rs:231 truncating variant is deliberate and documented (mirrors SQLite CAST), so only the ci_main half is a defect; moving the floor helper to a clock module is behaviour-preserving, but secrets/self_service.rs also imports it from the store (extra call sites to migrate).
- **Impact**: A conversion with a store-specific justification is a de-facto crate utility reached through an unrelated module (ci_main depends on secrets for arithmetic); two same-named functions differ on negative inputs, so moving a caller from one to the other silently changes results. Changing the secrets store's convention would break ci_main's staleness check.
- **Refactor direction**: Move a general `epoch_whole_seconds(f64) -> i64` (floor) next to the clock helpers (crate::time or overlord_core::clock) and have secrets, ci_main use it; keep prompts' truncation only if it must mirror SQLite's CAST, renamed to say so (e.g. sqlite_cast_seconds), otherwise use the shared one.
- **Severity & priority**: low (reported low), priority 15, confidence 0.65, fixable safely: yes
- **Status**: open

### r5-state-api-3

- **Category**: State management
- **Pattern**: Long-lived runtime cache stored in the test-seam struct
- **Location**: crates/overlord/src/api/routes/titles.rs: TitlesSeams.titler (l.27-31), titler (l.37-43); rooted in api/mod.rs Seams
- **Evidence**: TitlesSeams is documented as 'what this group may be handed instead of its production default', yet its `titler: Arc<OnceLock<Titler>>` is the production Titler built lazily from the first request's deps (`seams.titler.get_or_init(...)`) and shared by every later request. Same shape as r3-state-api-2 (deferred: api/mod.rs Seams), still present.
- **Verification**: titles.rs:25-43 stores the production Titler in a OnceLock inside TitlesSeams, lazily built from the first request's deps; the real problem is rooted in api/mod.rs Seams, which is off-limits (PR #175). Moving the Titler construction to router build requires editing api/mod.rs, so only the deferred form applies.
- **Impact**: Runtime state hides in a struct readers take for test overrides; the titler's env and clock are whichever request built it.
- **Refactor direction**: Build the Titler when the router/ApiDeps are built and keep only the `model` override in TitlesSeams.
- **Severity & priority**: low (reported low), priority 15, confidence 0.85, fixable safely: no
- **Status**: open

### r5-state-node-1

- **Category**: State management
- **Pattern**: Mutable global cache with hidden env dependency
- **Location**: crates/overlord/src/github_app/daemon.rs: static SHARED / DaemonGithub::shared
- **Evidence**: A process-wide Mutex<BTreeMap<PathBuf, Arc<DaemonGithub>>> is keyed only by state dir; the first caller's env decides the HTTP client and clock (EnvGithub::new(env), clock_from_env(env)) and later callers with a different env silently get that instance. About ten callers in cli/merge.rs, cli/guard.rs and cli/subject.rs reach it through ctx.env.
- **Verification**: daemon.rs:99,128-150 holds a static per-state-dir cache whose first caller's env fixes HTTP client and clock; the doc comment (lines 125-127) states this, and production uses one env per process. Real hidden-global smell but only matters for tests/embedding; removing it means threading an Arc through ~10 CLI callers, so a safe fix is wide and low value.
- **Impact**: Callers cannot see from the signature that the result depends on which env came first; a second env for the same state dir (tests, an embedded daemon) gets the first one's clock and HTTP base. The cache cannot be reset.
- **Refactor direction**: Build DaemonGithub once at the composition root (daemon/CLI context) and inject it through ctx, dropping the static map.
- **Severity & priority**: low (reported low), priority 15, confidence 0.6, fixable safely: no
- **Status**: open

### r5-arch-daemon-5

- **Category**: Architecture coherence
- **Pattern**: Inverted layering: feature modules depend on the HTTP layer
- **Location**: crates/overlord/src/plugins/api.rs:21, plugins/frame.rs:22, plugins/github.rs:30, plugins/transcript.rs:11, vigie/forward.rs:17,93-99, lavish/proxy.rs:15; daemon/compose.rs:94,340 (api::routes::panel::FootprintRunning)
- **Evidence**: plugins and vigie import api::http::{ApiError, Call, Principal, Outcome}, api::Shared and api::transcript::Transcript; api in turn imports plugins/vigie/lavish (cycles api<->plugins, api<->vigie). The footprint runner predicate type FootprintRunning is defined in api/routes/panel and flows through the daemon composition root.
- **Verification**: FootprintRunning is defined in api/routes/panel/mod.rs:40 yet used by daemon/compose.rs:94,340 and daemon/mod.rs:297; plugins/vigie import api::http types. Moving them requires editing api/mod.rs:363 and daemon/mod.rs (off-limits); wide cross-module refactor.
- **Impact**: Domain behaviour is expressed in HTTP types; changing the API envelope reaches into plugins and vigie, and the daemon root depends on a route module for a plain Fn type.
- **Refactor direction**: Move Call/Principal/ApiError/Shared and FootprintRunning to a neutral module (e.g. crate::http_types or next to footprint::runner) that api and features import.
- **Severity & priority**: low (reported low), priority 12, confidence 0.7, fixable safely: no
- **Status**: open

### r5-arch-rustlib-3

- **Category**: Architecture coherence
- **Pattern**: Low cohesion of the shared core crate: daemon-only placement rules force core to depend on the node protocol (re-report of the deferred part of round-1 arch-rustlib-5; placement.rs now free)
- **Location**: crates/overlord-core/src/placement.rs:22 (use overlord_node_proto::NodeId); crates/overlord-core/Cargo.toml (overlord-node-proto dependency)
- **Evidence**: The only non-test overlord_node_proto import in core is placement.rs:22. Every consumer of overlord_core::placement is in crates/overlord (swarm/placement.rs, swarm/dispatch.rs, swarm/sessions_life.rs, store/tickets.rs, cli/lifecycle.rs, node/enroll.rs, config/stored.rs, ci_main/pass.rs, watch429/pass.rs). overlord-db mentions it only in a comment (migrations.rs:1152). Round 1 deferred this to sec-node-hardening; core/placement.rs is no longer off-limits. core's doc (lib.rs:1) describes it as what the crates share.
- **Verification**: placement.rs:22 is the only non-test use of overlord_node_proto in core (Cargo.toml:35) and all consumers of overlord_core::placement are in crates/overlord. Moving it requires changing imports in off-limits files (swarm/placement/tests.rs, tests/spawn_special/placement_guard.rs) plus moving core/src/tests/placement.rs, so it cannot be done safely now.
- **Impact**: Every build of core, including the guard and overlord-db, links the node-protocol crate. A change to the daemon's placement policy recompiles overlord-db and everything that depends on core, and the crate boundary misstates what is shared.
- **Refactor direction**: Move placement's pure rules into overlord::swarm::placement as a pure submodule (it already wraps them) and drop overlord-node-proto from core's [dependencies]. The off-limits swarm/placement/tests.rs import path changes, so the move may need to wait for that PR.
- **Severity & priority**: low (reported low), priority 12, confidence 0.85, fixable safely: no
- **Status**: open

### r5-clarity-daemon-6

- **Category**: Code clarity
- **Pattern**: Misleading names: check_* that validates nothing
- **Location**: crates/overlord/src/mcp_auth/pass.rs:156 (check_every)
- **Evidence**: `pub(crate) fn check_every(env: &Env) -> Result<f64, Error>` reads `mcp-auth.check-every-seconds` and returns the number of seconds; its sibling at :167 is `reload_limit(env) -> Result<Duration, Error>`. Across the slice every other `check_*` (telemetry/config.rs:39-113, vigie/config.rs:114/211, plugins/dev.rs:45, mcp_servers.rs:132, terminal/mod.rs:43) is a validator returning Result<(), Error>.
- **Verification**: crates/overlord/src/mcp_auth/pass.rs:156 check_every reads a setting and returns f64 seconds (used at pass.rs:144, re-exported mcp_auth/mod.rs:27, test config_settings.rs:1938), unlike a validator Result<(), Error>; sibling reload_limit at :167 returns Duration. Name is mildly misleading but a pure rename is safe (3 call sites, none off-limits).
- **Impact**: A reader of the call site expects a validation step, not a setting read; the sibling returns a Duration while this one returns bare f64 seconds.
- **Refactor direction**: Rename to `check_interval` / `mcp_check_every_seconds` (or return Duration like reload_limit).
- **Severity & priority**: low (reported low), priority 12, confidence 0.75, fixable safely: yes
- **Status**: open

### r5-clarity-node-6

- **Category**: Code clarity
- **Pattern**: Cryptic name
- **Location**: crates/overlord/src/node/placed.rs:215,306,386; node/offline.rs:133
- **Evidence**: `let on = &placed.node_name;` and `let on = || placed.iter().filter(...)` use `on` as the name of a node (elsewhere `node`).
- **Verification**: `on` names a node in placed.rs:215,306,351,386 (`let on = &placed.node_name`, `|(_, on)|`), and in offline.rs:133 it is a closure listing placements on a node, while neighbouring code uses `node`/`node_name`. Purely cosmetic, files not off-limits (only offline/tests.rs is held); the rename is local and behaviour-preserving, though the offline.rs closure reads acceptably as is.
- **Impact**: `on` reads as a preposition/boolean; same concept is `node`, `node_name`, `on` in neighbouring code.
- **Refactor direction**: Rename to `node_name`/`on_node` consistently.
- **Severity & priority**: low (reported low), priority 12, confidence 0.8, fixable safely: yes
- **Status**: open

### r5-complex-daemon-7

- **Category**: Appropriate complexity
- **Pattern**: High parameter count
- **Location**: crates/overlord/src/client.rs run (l.136); crates/overlord/src/vigie/handoff.rs hand_off (l.133); crates/overlord/src/doctor/fix.rs npm_install (l.144); crates/overlord/src/lavish/runtime.rs watch_exit (l.626); crates/overlord/src/plugins/settings.rs write (l.141)
- **Evidence**: Each takes 7 parameters: client::run (registry, argv, env, stdin, out, err, own_process: bool), npm_install (pin, root, dir, env, exec, manifest, lock), watch_exit (live, clock, env, exited, gone, started, tail), plugins::settings::write (db, workspace, plugin_id, decls, key, value, now), hand_off (env, caller, db, notify, key, id, now).
- **Verification**: All five signatures exist with 7 parameters (client.rs:136, vigie/handoff.rs:133, doctor/fix.rs:144, lavish/runtime.rs:626, plugins/settings.rs:141); none are off-limits. They are exactly at clippy's threshold and mostly distinct types, so swap risk is overstated; only client::run's trailing own_process bool is really unlabeled. Grouping is feasible but touches many callers for little gain.
- **Impact**: Seven positional arguments, several of the same type (&Path/&str pairs: root/dir, manifest/lock, key/id, workspace/plugin_id/key), allow silent swaps at call sites; client::run's trailing `own_process: bool` is an unlabeled flag.
- **Refactor direction**: Group the IO triple (stdin,out,err) of client::run into a Streams struct; group the wiring of watch_exit (live, clock, env) into the runtime's own struct; for npm_install pass an Install{root,dir,manifest,lock}.
- **Severity & priority**: low (reported low), priority 12, confidence 0.6, fixable safely: yes
- **Status**: open

### r5-state-daemon-2

- **Category**: State management
- **Pattern**: Mutable process-global written by one task and read through an injected seam
- **Location**: crates/overlord/src/omp.rs: static READY, ready(), refresh_readiness (lines ~221-245); wired at api/mod.rs:379 and daemon/mod.rs:669-675
- **Evidence**: READY is a LazyLock<Mutex<Result<(),String>>> initialised to Err("omp not checked yet"), mutated only by refresh_readiness(env) (called from daemon prepare_omp and its loop) and read by the zero-argument ready(), which api/mod.rs:379 wraps as HealthCheck(Arc::new(crate::omp::ready)). The health seam is injectable but its production value reads hidden global state: ready() has no parameters, and any in-process daemon (tests, a second ApiDeps) shares one answer and the 'not checked yet' initial Err.
- **Verification**: omp.rs:222-232 has the process-global READY LazyLock with zero-arg ready(), wired at api/mod.rs:379 and refreshed from daemon/mod.rs:669-675; the global is real but production has one daemon per process, so impact is minor. The fix requires changing api/mod.rs and daemon/mod.rs, both off-limits (open PRs), so it cannot be done safely now.
- **Impact**: Two daemons or tests in one process overwrite each other's readiness; /healthz correctness depends on call order of a global rather than on a handle the daemon owns. Low blast radius in production (one daemon per process).
- **Refactor direction**: Own the answer in a small Readiness handle (Arc<Mutex<..>>) created at the composition root, passed to refresh_readiness and cloned into HealthCheck.
- **Severity & priority**: low (reported low), priority 12, confidence 0.7, fixable safely: no
- **Status**: open

### r5-state-rustlib-1

- **Category**: State management
- **Pattern**: Mutable global read by a function whose signature hides it
- **Location**: crates/overlord-core/src/state.rs: static FORBIDDEN, StateDir::forbid, refuse_live (line ~33), StateDir::resolve
- **Evidence**: StateDir::forbid() flips a process-wide AtomicBool (set once, in crates/overlord/src/client.rs:180). refuse_live reads it, so StateDir::resolve(env) and Db::open refuse every path depending on a global that is not in the Env they take. resolve already takes an explicit Env, which carries every other input (OVERLORD_STATE_DIR, home). The flag cannot be reset, so an in-process test of the client path poisons all later resolve calls in the same test binary.
- **Verification**: The static FORBIDDEN (crates/overlord-core/src/state.rs:130) is set by StateDir::forbid (client.rs:180, the only production caller) and read in refuse_live (state.rs:35), so resolve/Db::open (overlord-db/src/lib.rs:355,395) depend on hidden process state not in Env. The test-poisoning claim is overstated: client.rs:179 only forbids when own_process is true, so in-process tests avoid it. A fix means carrying the standing through Env or a new parameter across overlord-core, overlord-db and every Db::open/resolve caller, which is a wide signature change for a one-caller flag, so not a cheap safe edit.
- **Impact**: Same (env) arguments give different results by process history; the client/server split is enforced out-of-band, and tests that call forbid need a separate process. Narrow: only one production caller.
- **Refactor direction**: Carry the 'client' standing in Env (or a StateAccess value passed to resolve/Db::open) set at the composition root in client.rs, and delete the static.
- **Severity & priority**: low (reported low), priority 12, confidence 0.8, fixable safely: no
- **Status**: open

## Needs a human

Real behaviour defects, not refactors. Each goes to the main session as a follow-up ticket proposal; none is fixed here because the loop fixes behaviour-preserving changes only.

- `r5-state-daemon-1`: footprint/ranked_for.rs `root()` holds the `roots` mutex while it runs `git rev-parse` and caches a failed lookup (a timeout too) for the life of the daemon; the existing test expects exactly one `root_of` call for a missing path.
- `r5-state-node-3`: browser/mux.rs `Mux.contexts` gains an entry on `Target.createBrowserContext` and never loses it, so each context leaks one string pair.
- `r5-arch-node-2`: github_broker.rs `source_for_daemon` resolves the state dir with `guard::session::state_dir`, which keeps an empty `OVERLORD_STATE_DIR`, while `StateDir::resolve` rejects it; the App token source can look in the wrong directory.
- `r5-design-orch-2`: merge/push_grants.rs:371 takes a session's newest open ticket where `store/tickets.rs:510` takes the oldest as its head.

Also open and not fixable without touching a file another pull request holds: `r5-arch-api-2`, `r5-arch-daemon-4`, `r5-arch-daemon-5`, `r5-clarity-api-1`, `r5-state-daemon-2`, `r5-state-api-3` (see their rows). They become fixable once #175, #194 and #196 merge.

## Considered but not flagged

- `r5-arch-orch-2` (Fat interface / leaky abstraction: the session-host port carries node placement and daemon lifecycle ops that…): refuted. Same finding was declined in round 4 (r4-design-orch-3, scan-round-4.md:2463-2476) as deliberate design with cross-package churn: splitting the trait touches every Backend impl (supervisor, remote, on_runtime, fake) and held session_host.rs, and that reason still holds. A runtime refusal default is a documented design choice, n…
- `r5-clarity-orch-4` (Local reimplementation of an existing helper under a different name): refuted. The helpers are not equivalent: panel_read.rs:221 js_cut keeps a lone high surrogate via from_utf16_lossy, producing U+FFFD at a split pair, whereas overlord-core json.rs:90 slice_utf16 drops the whole pair (its doc says so). Swapping would change output at DOING_CUT boundaries, violating behaviour preservation; the allocation …
- `r5-clarity-rustlib-7` (Repeated magic length in key patterns): refuted. enroll.rs:23,28,40,45 repeat {43} and :34 has {86}, but each newtype's adjacent doc comment states the byte length and base64url encoding, so the relation is documented where used; schemars attribute patterns are expected as literals, so a shared const likely cannot be used and a macro adds indirection for five uses. Not a real…
- `r5-complex-api-1` (Long function with high cyclomatic complexity mixing validation, GitHub reads, gates, notifications and revie…): refuted. Same finding as r4-complex-api-1, partly fixed and declined in docs/quality/scan-round-4.md row 21 because update's effects interleave db writes, GitHub reads and notices. The code at cli/merge.rs:480-620 is the post-round-4 shape: best_effort already dedupes the notify blocks, and the remaining phases are sequential with order…
- `r5-complex-api-5` (Handler doing authorization, workspace gating, manifest lookup, grant review and capability minting in one bo…): refuted. plugin_frame (api/routes/plugins.rs:324-410) is a flat sequence of guard clauses with early `return Err`, with no nesting beyond depth 2 and no loops. The order of refusals reads top to bottom, which is the intended policy ordering, and the one nested flat_map is trivial. It is long but not complex, and extraction would not red…
- `r5-complex-node-7` (Long linear orchestration function (documented sequence, borderline)): refuted. upgrade/run.rs:1222 upgrade_to is a flat, documented linear sequence of already-delegated phases (resolve_target, restart_core, await_health, ensure_vigie, roll_back); the finding itself concedes no structural change is needed. No real defect, only an optional extraction.
- `r5-dead-orch-1` (Unreferenced export: pub function reached only from tests, while the module doc presents it as the stack's in…): refuted. Round 1 (docs/quality/scan-round-1.md:1977, dead-orch-9) already examined and declined this same finding; the reason still holds. check_stack (stack.rs:299) is a one-line wrapper over check_with, which is the same code check_part_change runs in production, and the module doc (stack.rs:24-27) ends by saying every save runs the c…
- `r5-state-daemon-3` (Process-wide static lock standing in for per-file serialisation): refuted. The three static mutexes (models_file.rs:89, api/dismissals.rs:15, skill_sources.rs:48) serialise rare, low-frequency read-modify-writes; skill_sources' DISABLED_WRITE guards omp's single global `disabledExtensions` setting, so a global lock is correct there, and the finding itself traces no lost update or real contention. Docu…
- `r5-state-node-4` (Inconsistent memory/db write policy): refuted. placed.rs:166-176 documents persist as 'a change already made in memory: whether it was saved', logged on failure, with a restarted central reading the last row; persist_one even tracks saved_events_through to retry. The memory-first policy for live state vs db-first for place/choose is deliberate (a live session must reflect r…
- `r5-state-orch-3` (Process-global mutable registry): refuted. swarm/worktree.rs:30-64 documents the process-wide table as intentional (git's lock is process-wide). RepoLock is private to the module and repo_lock is the only place that clones the Arc, so the strong_count==2 invariant is local and commented. The finding itself concedes this and describes only a hypothetical future clone sit…
