# Code quality scan — round 4

**Config**: target=`crates/*/src`, `web/src` on main 3647872 (rounds 1-3 merged: #151, #152, #158, #159, #170, #171; the round-3 guard ticket #166 merged) · depth=thorough · focus=all · stack=react (react-core, react-architecture, react-tooling, web-platform) for `web/src`; no pack for Rust (generic categories) · find-model=`mimic/auto:medium` (40 reviewers: 6 generic categories × 6 slices `rustlib`/`orch`/`daemon`/`node`/`api`/`web`, plus 4 React and web-platform lenses) · check-model=`mimic/auto:high` scout (47 checkers, batches of ≤7) · exclude=generated (`routeTree.gen.ts`, `api/schema.rs`, `packages/api`, `openapi.json`, `tokens.css`), vendored, build outputs, lockfiles, test code (read as evidence only), frozen migration steps, the source files of the open pull requests #124, #175, #176, #179, #181, #182, #183

**Summary**: 211 findings confirmed (1 high / 54 medium / 156 low), 12 refuted in verification. No Critical finding.

**High finding**: `r4-complex-daemon-4`. A checker traced it and the integrator confirmed the trace: ci-main sets the restarted run's `pending_seen` flag in memory (`ci_main/pass.rs:514-518`), then returns `Idle` before the only `state.save` (`pass.rs:521`, `:557`). The next pass reloads the state from disk, so when the check links name no attempt (attempt 0), a red on the restart is read as `Idle` forever (`decide.rs:33-49`): main stays red with no ticket and no notice. This is a behaviour bug, so it is not fixed in a behaviour-preserving round. It went to the ticket `ci-main-restart-pending-lost`, and round 5 re-scans after it merges. The behaviour bugs rated low or medium (clipboard guard, process-runner race, settings loader) went to `quality-r4-minor-bugs`.

**Fixed in this round's pull requests**: 116 fixed, 45 partly fixed, 4 handed to their own tickets, 9 deferred (files another pull request or ticket held, or frozen migration code), 37 declined (the fix would change behaviour, or a wide refactor does not pay for its risk; each says why).

**Behaviour**: every change keeps behaviour. Two edges are worth naming. Reading the guard's parse budget outside a parse now fails instead of running unbounded, and no real path reaches it (`r4-state-rustlib-5`). A told hung-session episode is now dropped once its session is retired and its reviewer holds nothing (`r4-state-orch-4`).

**Coverage**: each reviewer had a request budget, so slices were covered by targeted reads of their largest and most-connected files plus pattern searches, not a line-by-line read.

## Ranked findings

| rank | priority | severity | category | location | pattern | status |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 85 | high | Appropriate complexity | crates/overlord/src/ci_main/pass.rs: ci_main (lines 466-559) | Orchestration function mixing decision logic, side effects and state … (`r4-complex-daemon-4`) | ticket: ci-main-restart-pending-lost |
| 2 | 70 | medium | Code clarity | web/src/features/chat/turn.ts spanOf (lines 13-23) vs packages/core/src/chat/fold.ts span… | Duplicated helper under two names (`r4-clarity-web-1`) | fixed |
| 3 | 70 | medium | Design principle adherence | web/src/lib/copy.ts (copyText l.11-13, useCopy.copy l.31-38); web/src/features/inbox/foll… | Duplicated logic (DRY): clipboard write spelled three times, two copi… (`r4-design-web-1`) | ticket: quality-r4-minor-bugs (behaviour change: the guarded copy shows a failure notice … |
| 4 | 60 | medium | Code clarity | crates/overlord/src/session_host.rs:213-223 (status_word), SessionPane.status: Option<Str… | Magic strings: pane status words "idle" / "working" / "blocked" produ… (`r4-clarity-api-2`) | partly fixed: SessionPane.status stays `Option<String>`, and swarm/reviewer/mcp_auth stil… |
| 5 | 60 | medium | Appropriate complexity | crates/overlord/src/node/link.rs:1123-1445 Links::take | Long function with very high cyclomatic complexity (one frame dispatc… (`r4-complex-node-1`) | declined: splitting Links::take/serve/check (frame dispatch under the nodes lock, handsha… |
| 6 | 55 | medium | Architecture coherence | crates/overlord/src/cli/tools.rs: enum Role l.24-95 (Role::of, Role::instructions), tool_… | Inverted layering: the session-role domain concept lives in the CLI's… (`r4-arch-api-1`) | fixed |
| 7 | 55 | medium | Architecture coherence | crates/overlord/src/approvals.rs:19 (use crate::cli::Inputs), :37-57 needs_approval, :89 … | Inverted layering + shotgun surgery: the approval policy is keyed by … (`r4-arch-daemon-2`) | partly fixed: the verb-path table stays in approvals.rs (moving the reason onto every reg… |
| 8 | 55 | medium | Architecture coherence | crates/overlord/src/merge/land.rs adopt_update:508-529, adopt_renumber:643-673, note_step… | Leaky abstraction / shotgun surgery: slot state machine and head adop… (`r4-arch-orch-1`) | fixed |
| 9 | 55 | medium | Dead code and unused artifacts | crates/overlord/src/node/lease.rs: check (l.308-316), check_op (l.318-321), LeaseError::t… | Production lease-check chain reached only from tests; the documented … (`r4-dead-node-1`) | partly fixed: docs corrected; functions kept |
| 10 | 55 | medium | Design principle adherence | crates/overlord/src/cli/merge.rs admin_revoke (l.1633-1669) and push_revoke (l.1744-1789)… | Duplicated logic (DRY): who-may-revoke-whose authority rule copied be… (`r4-design-api-1`) | fixed |
| 11 | 55 | medium | Design principle adherence | crates/overlord/src/config/daemon.rs:277-305 write_private (+ Mode0600 trait l.265-273); … | Duplicated logic (DRY) with drift: config/daemon.rs write_private is … (`r4-design-daemon-1`) | fixed |
| 12 | 55 | medium | Design principle adherence | crates/overlord/src/node/node_exec.rs Execs (l.242-291: waiting/wait/forget/forget_node/a… | Duplicated logic (DRY): three hand-written pending-request tables plu… (`r4-design-node-1`) | declined: the shared waiter table and capture/stop module need a parameterised stop polic… |
| 13 | 55 | medium | Design principle adherence | crates/overlord/src/merge/admin_grants.rs read_grants (L89-109), grant (L149-219), revoke… | Duplicated logic (DRY): the admin-merge and protected-push grant modu… (`r4-design-orch-1`) | fixed |
| 14 | 55 | medium | Design principle adherence | crates/overlord-node-proto/src/lib.rs: enum Body (l.133-~194), enum FrameType (l.199-225)… | Duplicated logic (DRY): the 25 wire frame tags spelled in five parall… (`r4-design-rustlib-2`) | fixed |
| 15 | 55 | medium | State management | crates/overlord/src/config/daemon.rs: write_private (l.280-310, static NEXT l.281) vs cra… | Second temp-file counter / atomic writer beside the crate's one (`r4-state-daemon-3`) | fixed |
| 16 | 55 | medium | State management | crates/overlord/src/swarm/rebrief.rs rebrief / rebrief_after / rebrief_after_write (lines… | Blocking OS file lock taken inside async verbs (shared lock state hel… (`r4-state-orch-1`) | fixed |
| 17 | 50 | medium | Architecture coherence | crates/overlord/src/guard/facts.rs: l.172-178 (SELECT name FROM sessions WHERE workspace=… | Leaky abstraction: guard facts query sessions, subjects and merge_slo… (`r4-arch-api-7`) | partly fixed: known_repos and owner_of's id branch keep their SQL (no store function exis… |
| 18 | 50 | medium | Architecture coherence | crates/overlord/src/node/offline.rs: open_tickets (l.157-166), wait_on_node / wait_one_on… | Leaky abstraction / circular dependency (ticket waits owned in two mo… (`r4-arch-node-3`) | declined: transaction ordering risk |
| 19 | 50 | medium | Architecture coherence | crates/overlord-core/src/guard/mod.rs: module doc l.1-5; Probe::record_protected_push l.2… | Leaky abstraction: a checker documented as pure still writes through … (`r4-arch-rustlib-3`) | partly fixed: the decision/effect split is not done |
| 20 | 50 | medium | Code clarity | crates/overlord/src/node/** (link.rs 8 sites, placed.rs 3, offline.rs 3, move.rs 3, node_… | Inconsistent convention: crate's one mutex helper bypassed (`r4-clarity-node-2`) | fixed |
| 21 | 50 | medium | Appropriate complexity | crates/overlord/src/cli/merge.rs: update (l.474-~612, ~140 lines) | Long multi-concern function with repeated best-effort notify blocks (`r4-complex-api-1`) | partly fixed: update and train_add are not split into stages (their effects interleave db… |
| 22 | 50 | medium | Appropriate complexity | crates/overlord/src/node/session.rs:168 NodeSessions::new | Constructor with 11 parameters (data clump, lint suppressed) (`r4-complex-node-3`) | fixed |
| 23 | 50 | medium | Design principle adherence | crates/overlord/src/supervisor/tickets.rs:697-727 tickets (stuck, ci_red, idle_nudge, nud… | Duplicated logic (DRY): stored-minutes-as-seconds conversion inlined … (`r4-design-daemon-3`) | fixed |
| 24 | 50 | medium | Design principle adherence | crates/overlord/src/node/node_exec.rs KILL_GRACE/DRAIN_GRACE (l.194-196), Captured/captur… | Duplicated logic (DRY): bounded-output capture and process-group shut… (`r4-design-node-2`) | declined: the shared waiter table and capture/stop module need a parameterised stop polic… |
| 25 | 45 | medium | Architecture coherence | crates/overlord/src/node/link.rs: struct Links (l.~189-212) and Links::take (l.1123-1446) | God Object (`r4-arch-node-1`) | declined: splitting Links::take/serve/check (frame dispatch under the nodes lock, handsha… |
| 26 | 45 | medium | Architecture coherence | crates/overlord/src/merge/land.rs read_view:110-133 (LAND_FIELDS:107), behind_by:136-151,… | Duplicated GitHub client: land.rs carries its own gh pr view / compar… (`r4-arch-orch-2`) | fixed |
| 27 | 45 | medium | Architecture coherence | crates/overlord-core/src/state.rs: subsystem file constants l.82-127 (SECRET_FILES l.111)… | God module: core::state mixes five unrelated concerns and knows every… (`r4-arch-rustlib-1`) | partly fixed: api_port stays in state (held upgrade/run.rs imports it), open_lock_file an… |
| 28 | 45 | medium | Appropriate complexity | crates/overlord/src/daemon/mod.rs: serve (lines 507-709) | God function: startup sequence of ~200 lines, 6 spawned tasks, nested… (`r4-complex-daemon-1`) | fixed |
| 29 | 45 | medium | Appropriate complexity | crates/overlord/src/node/link.rs:848-996 Links::serve and :1001-1120 Links::check | Long function mixing handshake phases (`r4-complex-node-2`) | declined: splitting Links::take/serve/check (frame dispatch under the nodes lock, handsha… |
| 30 | 45 | medium | Appropriate complexity | crates/overlord/src/merge/attach.rs:293-456 attach_pr | Long function mixing abstraction levels (`r4-complex-orch-1`) | fixed |
| 31 | 45 | medium | Appropriate complexity | web/src/features/chat/Composer.tsx Composer (lines 106-503) | Long function / god component (`r4-complex-web-1`) | partly fixed: citation-focus effect extracted to `useFocusOnNewCitation`; the prompt-row … |
| 32 | 45 | medium | Appropriate complexity | web/src/features/browser/BrowserLiveView.tsx BrowserScreen (lines 128-369) | Long function mixing abstraction levels (`r4-complex-web-3`) | partly fixed: `useBrowserLiveSocket(id)` extracted; mousePressed/mouseReleased branches m… |
| 33 | 45 | medium | Design principle adherence | crates/overlord/src/prompts/unreadable_pin.rs:29-34 clip; crates/overlord/src/supervisor/… | Duplicated logic (DRY) with drift: 'clip text to N with a closing …' … (`r4-design-daemon-2`) | partly fixed: the copies in memory/recall.rs, session_files/transcript.rs, titles.rs and … |
| 34 | 45 | medium | Design principle adherence | crates/overlord/src/merge/land.rs: GitHub calls read_view/behind_by/parents/update_branch… | Single responsibility: merge/land.rs combines a GitHub REST client, a… (`r4-design-orch-4`) | fixed |
| 35 | 45 | medium | State management | web/src/lib/storage.ts useHeldPerKey/useStoredList/useStoredSizes/usePersistedFlag (lines… | Two parallel models for browser-kept settings (module store vs per-co… (`r4-state-web-1`) | declined: behaviour change |
| 36 | 42 | medium | Architecture coherence | crates/overlord/src/node/session.rs: struct NodeSessions (l.125-158), NodeSessions::handl… | God Object / misleading boundary name (`r4-arch-node-2`) | partly fixed |
| 37 | 40 | medium | Architecture coherence | crates/overlord/src/config/stored.rs:94-198 (SWEEPER_*, FOOTPRINT_MODEL, WATCHERS_*, TITL… | Inconsistent ownership of settings: three conventions, and config dep… (`r4-arch-daemon-1`) | partly fixed: the config→cron registry inversion is gone and the row order is a declarati… |
| 38 | 40 | medium | Architecture coherence | web/src/features/dock/Dock.tsx:28-32 (imports BriefTab, BrowserLiveView, PluginFrame, Ses… | Circular dependencies between the dock feature and the features whose… (`r4-arch-web-1`) | declined: no behaviour-preserving fix (see verification) |
| 39 | 40 | medium | Code clarity | crates/overlord/src/daemon/mod.rs:507-709 serve() | Long function with nested async block (`r4-clarity-daemon-5`) | fixed |
| 40 | 40 | medium | Appropriate complexity | crates/overlord/src/merge/pass.rs:112-226 tell | Long function with nested match, loop and closure (`r4-complex-orch-3`) | fixed |
| 41 | 40 | medium | Appropriate complexity | crates/overlord-core/src/guard/mod.rs:453-528 check_bash, classify_bash, traced_bash, bas… | High parameter count and data clump threaded through a wrapper chain (`r4-complex-rustlib-5`) | fixed |
| 42 | 40 | medium | Design principle adherence | crates/overlord-core/src/state.rs (whole module: constants l.21-111, StateDir l.129-226, … | SRP violation: module mixing unrelated concerns (re-report of design-… (`r4-design-rustlib-3`) | partly fixed: same as arch-rustlib-1 (time + log sink moved; imports not migrated, re-exp… |
| 43 | 38 | medium | Appropriate complexity | crates/overlord/src/swarm/part_edit.rs:744-854 promote_rules | Long function, sequential validate+write+patch (`r4-complex-orch-4`) | fixed |
| 44 | 35 | medium | Architecture coherence | crates/overlord/src/store/sessions.rs:22-23, 734, 749 (merge::train::rename_driver_in), 8… | Layer inversion / bidirectional dependency: store calls up into merge… (`r4-arch-orch-4`) | declined: wide cascade move |
| 45 | 35 | medium | Appropriate complexity | crates/overlord/src/node/session.rs:281-381 NodeSessions::handle; browser/mux.rs:552-668 … | Large dispatch and long functions with nested branches (`r4-complex-node-6`) | partly fixed |
| 46 | 35 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/programs.rs:873 extra_wrapper (L873-1013) | Long function with ~58 branch points and a copy-pasted table in match… (`r4-complex-rustlib-2`) | fixed |
| 47 | 35 | medium | Appropriate complexity | crates/overlord-db/src/history.rs:83 create_and_backfill (L83-235) | Long function / SQL-row mapping with three abstraction levels (`r4-complex-rustlib-4`) | declined: create_and_backfill is migration step 54's code (overlord-db history.rs), a fro… |
| 48 | 35 | medium | Design principle adherence | crates/overlord-core/src/guard/mod.rs::Probe (l.209-295); implementor crates/overlord/src… | Interface segregation gap (re-report of r3-design-rustlib-2; guard/mo… (`r4-design-rustlib-1`) | declined: a supertrait split of Probe touches ~15 implementors, most in crates/overlord (… |
| 49 | 32 | medium | Appropriate complexity | crates/overlord/src/merge/pass.rs:398-488 SlotsPass::run_slot | High cyclomatic complexity, many early exits (`r4-complex-orch-2`) | partly fixed: heads stays an out-param |
| 50 | 30 | medium | Appropriate complexity | crates/overlord-core/src/guard/shell.rs:1185 Parser::param (L1185-1340) | Long function, ~150 lines of logic, one 15-arm destructuring match (`r4-complex-rustlib-1`) | fixed |
| 51 | 30 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/programs.rs:150 written_operands (L150-267) | Long function mixing per-program operand tables with a nested closure… (`r4-complex-rustlib-3`) | fixed |
| 52 | 30 | medium | Appropriate complexity | crates/overlord-core/src/ticket_history.rs:293 slot_event_entry; also :251 merge_event_en… | High parameter count: 7 positional args of mixed primitive types (`r4-complex-rustlib-6`) | partly fixed: public signature kept (caller merge/slots/rows.rs is another package's) |
| 53 | 30 | medium | Design principle adherence | crates/overlord/src/api/routes/** #[utoipa::path(responses(...))] — e.g. api/routes/promp… | Duplicated logic (DRY): shared auth/limit OpenAPI responses spelled o… (`r4-design-api-2`) | declined: no behaviour-preserving fix (see verification) |
| 54 | 28 | medium | Appropriate complexity | crates/overlord/src/swarm/reconcile.rs:648-740 reconcile_ticket | Deep nesting and many branches in a loop (`r4-complex-orch-6`) | fixed |
| 55 | 25 | medium | Appropriate complexity | crates/overlord-core/src/exec.rs:545-670 run (sync) and run_async | Duplicated spawn/stdin/stop-loop between sync and async runners (`r4-complex-rustlib-7`) | declined: what is shared is already helpers (command, Stopping, ran, cannot_start); the r… |
| 56 | 60 | low | Design principle adherence | crates/overlord/src/merge/train/lifecycle.rs L77-78 (`pub use ensure_train_for_slot as tr… | Unnecessary indirection (KISS): a transitional alias left after its r… (`r4-design-orch-5`) | fixed |
| 57 | 55 | low | Code clarity | crates/overlord/src/node/approval.rs:556-557 (decide, OpBody for the approved run) | Magic value with stale explanation (named constant bypassed) (`r4-clarity-node-1`) | fixed |
| 58 | 55 | low | react-architecture | web/src/routes/_authed/settings.tsx:16-42 (Route); read at packages/core/src/settings/set… | Rule 18: an SPA route has no loader, so its reads start on mount and … (`r4-react-arch-1`) | ticket: quality-r4-minor-bugs (behaviour change: a loader changes fetch timing) |
| 59 | 50 | low | Dead code and unused artifacts | crates/overlord-core/src/guard/mod.rs GitCall (l.321-326) | Unreferenced exported type (round-3 r3-dead-rustlib-1, deferred then;… (`r4-dead-rustlib-3`) | fixed |
| 60 | 50 | low | Design principle adherence | crates/overlord/src/merge/admin_grants.rs grant (L160-176) and request (L235-250); compar… | Duplicated logic with drift: admin_grants inlines the ladder refusals… (`r4-design-orch-2`) | fixed |
| 61 | 45 | low | Architecture coherence | crates/overlord/src/api/auth/mod.rs:1-4,12 (pub use crate::audit; pub use crate::digest::… | Compatibility re-export shim left by a move: two import paths for the… (`r4-arch-api-2`) | fixed |
| 62 | 45 | low | Code clarity | crates/overlord/src/session_host.rs:34-51 (struct SessionPane, fields session/env_session… | Misleading names: SessionPane.session holds a 'running' marker, not a… (`r4-clarity-api-1`) | partly fixed: the field renames are deferred |
| 63 | 45 | low | Code clarity | web/src/features/chat/ComposerMenus.tsx:65 and :84 | Magic number repeated: upload limit as prose literal (`r4-clarity-web-2`) | fixed |
| 64 | 45 | low | Dead code and unused artifacts | crates/overlord-core/src/github.rs open_prs (l.543-573), OpenPrJson (l.531-538), OPEN_PR_… | Unreferenced export with private helpers that exist only for it (`r4-dead-rustlib-1`) | fixed |
| 65 | 45 | low | react-core | web/src/features/browser/BrowserLiveView.tsx BrowserScreen, lines 147-149 (heldNow) and o… | RC-14/RC-08: ref written during render as a latest-value mirror (comp… (`r4-react-core-1`) | fixed |
| 66 | 45 | low | State management | crates/overlord/src/ci_main/pass.rs: fn lock (l.156-158); crates/overlord/src/plugins/git… | Poison-tolerant locking bypasses the crate's shared helper (`r4-state-daemon-4`) | partly fixed: same remainder as r4-design-daemon-4 |
| 67 | 40 | low | Architecture coherence | crates/overlord/src/cli/verbs.rs:14 (use crate::api::files::{image_roots, under}), doc_pa… | Leaky abstraction: CLI verb reimplements the host-file access policy … (`r4-arch-api-4`) | declined: behaviour change |
| 68 | 40 | low | Architecture coherence | crates/overlord/src/merge/slots/mod.rs:46-49 (pub use store::sessions::orchestrator_name;… | Compatibility re-export aliases between store and merge::slots (re-re… (`r4-arch-orch-5`) | fixed |
| 69 | 40 | low | Code clarity | crates/overlord/src/cli/guard.rs:252 (run_process_request), :281 (file_queue); cli/jobs.r… | Magic numbers: seconds-to-milliseconds factor still inlined beside th… (`r4-clarity-api-7`) | fixed |
| 70 | 40 | low | Code clarity | crates/overlord/src/mcp_auth/login.rs:219-222 now_ms; crates/overlord/src/mcp_auth/probe.… | Duplicated unit conversion with repeated lint allows (`r4-clarity-daemon-6`) | fixed |
| 71 | 40 | low | Code clarity | crates/overlord/src/swarm/waiting_on.rs Row.pr_checks (147), rows() 169-171, one() 341-354 | Stringly typed value re-matched against literals after an enum exists (`r4-clarity-orch-4`) | fixed |
| 72 | 40 | low | Code clarity | overlord-core/src: state.rs (module doc line 3, parse_ts doc ~301, 'LIVE_TABLE' in overlo… | Comments written against a removed TypeScript implementation (legacy … (`r4-clarity-rustlib-1`) | fixed |
| 73 | 40 | low | Appropriate complexity | crates/overlord/src/cli/merge.rs: status (l.706-~795, ~91 lines) | Verb mixing query, sorting, JSON mode and text rendering (`r4-complex-api-8`) | fixed |
| 74 | 40 | low | Design principle adherence | crates/overlord/src/node/link.rs (19 sites, e.g. transfer_done l.831-836, transfer_ended … | Duplicated logic (DRY): inline poison-tolerant locking bypasses crate… (`r4-design-node-3`) | fixed |
| 75 | 40 | low | Design principle adherence | crates/overlord/src/swarm/start.rs mark_started (L71-77); crates/overlord/src/swarm/dispa… | Duplicated logic (DRY): ticket queries written as raw SQL in swarm an… (`r4-design-orch-6`) | partly fixed: the store accessor additions and their merge/ci_main callers are outside th… |
| 76 | 40 | low | State management | crates/overlord/src/config/settings.rs: static SLOTS (l.82), register_slot (l.85), slot/s… | Mutable global registry (singleton with mutable state) for a single s… (`r4-state-daemon-1`) | fixed |
| 77 | 35 | low | Architecture coherence | crates/overlord/src/cli/merge.rs: own_ticket l.58-75, own_slot l.111-120, main-or-orchest… | Authorization rules for merge slots scattered inside CLI handlers (`r4-arch-api-5`) | declined: behaviour change |
| 78 | 35 | low | Architecture coherence | web/src/features/shell/Footer.tsx:87-96 (signOut); web/src/pwa.ts:15,133,191 (composerDra… | Sign-out / reload lifecycle of client-held state is scattered over th… (`r4-arch-web-3`) | fixed |
| 79 | 35 | low | Architecture coherence | web/src/features/table/panelParts.tsx:8,42-54 (usePanelFocus) | Upward dependency: generic table utilities know the dock's internals (`r4-arch-web-4`) | fixed |
| 80 | 35 | low | Code clarity | crates/overlord/src/rpc/supervisor/mod.rs:263-304 (struct Entry, field session), :720-727… | Inconsistent terminology: Entry.session is a session file path while … (`r4-clarity-api-3`) | fixed |
| 81 | 35 | low | Code clarity | crates/overlord/src/guard/host.rs:529-545 (Probe impl protected_push, renumber_push, reco… | Misleading names: inverted-sense boolean predicates in the push gate … (`r4-clarity-api-6`) | deferred: R4FixCore |
| 82 | 35 | low | Code clarity | crates/overlord/src/daemon/boot.rs:21-22 SNAPSHOT_SECONDS (uses at 205, 261, 304-305, 319… | Misleading name (`r4-clarity-daemon-2`) | fixed |
| 83 | 35 | low | Code clarity | crates/overlord/src/config/settings.rs:236-408 settings() | Magic strings duplicated / order encoded positionally in a 172-line b… (`r4-clarity-daemon-4`) | fixed |
| 84 | 35 | low | Code clarity | crates/overlord/src/node/link.rs:102 Taken::take, node/link.rs:1123 Links::take, node/mov… | Inconsistent terminology: one verb `take` for five unrelated operatio… (`r4-clarity-node-3`) | fixed |
| 85 | 35 | low | Code clarity | crates/overlord/src/swarm/dispatch.rs:595 `slice_utf16(d.body, 500)`; swarm/fallback.rs:2… | Magic numbers and strings in logic (`r4-clarity-orch-8`) | partly fixed: the ladder level literals are in merge/ (not this package) |
| 86 | 35 | low | Code clarity | web/src/features/artifacts/EndReviewButton.tsx:5 (ARMED_MS = 4000) vs web/src/features/ch… | Same constant name, different meaning (`r4-clarity-web-7`) | fixed |
| 87 | 35 | low | Dead code and unused artifacts | crates/overlord/src/cli/access.rs of_vigie (l.241-251) | Production pub function reached only by tests (ungated) (`r4-dead-api-1`) | fixed |
| 88 | 35 | low | Dead code and unused artifacts | crates/overlord/src/isolation/users.rs UserDb::user_by_uid (l.93-95) | Production pub method reached only by its own unit test (ungated) (`r4-dead-api-2`) | fixed |
| 89 | 35 | low | Dead code and unused artifacts | crates/overlord/src/pins.rs end_due (lines 1486-1497) | Unreferenced export (production fn reached only from tests) (`r4-dead-daemon-1`) | fixed |
| 90 | 35 | low | Dead code and unused artifacts | crates/overlord/src/browser/mux.rs: Mux::has_conn (l.1109-1112) | Production method used only by tests (`r4-dead-node-3`) | fixed |
| 91 | 35 | low | Dead code and unused artifacts | crates/overlord/src/vault/scan.rs: added_hits (l.41-47) | Production wrapper used only by tests (`r4-dead-node-4`) | fixed |
| 92 | 35 | low | Dead code and unused artifacts | crates/overlord/src/upgrade/advise.rs: NO_RESULT_SECONDS (l.55-60) | Production constant used only by tests (`r4-dead-node-5`) | fixed |
| 93 | 35 | low | Dead code and unused artifacts | crates/overlord-core/src/github.rs branch_pr (l.501-519); doc link in url_pr (l.600) | Production export reached only from tests (`r4-dead-rustlib-2`) | fixed |
| 94 | 35 | low | Dead code and unused artifacts | web/src/components/ui/progress.tsx ProgressLabel (l.46), ProgressValue (l.56), export l.6… | Exported UI primitives that only their own story uses (round-1 dead-w… (`r4-dead-web-1`) | fixed |
| 95 | 35 | low | Design principle adherence | crates/overlord/src/cli/merge.rs lock (l.54-56); crates/overlord/src/cli/upgrade.rs lock … | Duplicated logic (DRY): crate::locks::lock ("the crate's one way to t… (`r4-design-api-3`) | fixed |
| 96 | 35 | low | Design principle adherence | crates/overlord/src/ci_main/pass.rs:156-158 fn lock; crates/overlord/src/plugins/github.r… | Duplicated logic (DRY): poison-tolerant locking still inlined instead… (`r4-design-daemon-4`) | partly fixed: ci_main/pass.rs is held (ci-main-restart-pending-lost); the other private `… |
| 97 | 35 | low | Design principle adherence | crates/overlord/src/node/follow.rs write_marker (l.158-163); crates/overlord/src/upgrade/… | Duplicated logic (DRY) with drift: hand-rolled temp-file-and-rename i… (`r4-design-node-4`) | fixed |
| 98 | 35 | low | react-core | web/src/features/chat/navigator/Navigator.tsx Navigator, line 283 (`log={log.current}` on… | RC-14: ref.current read during render and passed down as a prop (`r4-react-core-2`) | fixed |
| 99 | 35 | low | State management | crates/overlord/src/isolation/mod.rs: static DAEMON (l.48), daemon_isolation (l.51-56), d… | Mutable globals chained by call order: process-wide OnceLocks whose p… (`r4-state-api-1`) | deferred: own ticket |
| 100 | 35 | low | State management | crates/overlord/src/models_file.rs: static WRITE / writing() (l.89-93) used by mimic/mode… | Process-wide write locks duplicated per file and held by caller conve… (`r4-state-daemon-2`) | partly fixed: the cross-file `atomic_file::update` was not built (declined: behaviour cha… |
| 101 | 30 | low | Architecture coherence | crates/overlord/src/vault/mod.rs: resolved_of (l.28-45), value_of (l.47-~60); crates/over… | Circular dependency (node <-> vault) with the wire codec in the centr… (`r4-arch-node-5`) | declined: crosses crates |
| 102 | 30 | low | Architecture coherence | crates/overlord/src/api/token.rs:46 ensure_browser_key; crates/overlord/src/browser/mod.r… | Misplaced ownership (browser secret owned by the API module) (`r4-arch-node-8`) | fixed (already in tree) |
| 103 | 30 | low | Architecture coherence | crates/overlord-core/src/github.rs: gh_token (pub(crate), l.66-71), other_logins/gh_read … | Split ownership of GitHub identity across crates: core::github keeps … (`r4-arch-rustlib-2`) | fixed |
| 104 | 30 | low | Code clarity | crates/overlord/src/rpc/supervisor/mod.rs:280-283 (Entry.failing, failed); child.rs:686, … | Cryptic names: Entry.failing vs Entry.failed, two undocumented-vs-doc… (`r4-clarity-api-4`) | fixed |
| 105 | 30 | low | Code clarity | crates/overlord/src/api/routes/mcp.rs:132 (-32700), :138 (-32600), :179 (-32601) | Magic numbers: JSON-RPC error codes as bare literals (`r4-clarity-api-8`) | fixed |
| 106 | 30 | low | Code clarity | crates/overlord/src/daemon/boot.rs:1-4; daemon/compose.rs:2,7,64,92,214; jobs/queue.rs:2,… | Inconsistent terminology / unresolvable port-history references in do… (`r4-clarity-daemon-1`) | fixed |
| 107 | 30 | low | Code clarity | crates/overlord/src/github_broker.rs:35-36 IssuedToken.source, :78, :103-104, :192; githu… | Stringly-typed closed set (`r4-clarity-node-5`) | fixed |
| 108 | 30 | low | Code clarity | overlord-core/src/state.rs: hhmm (l.242), iso_millis (l.283), parse_ts (l.319, 348), date… | Magic numbers: time-unit literals repeated beside an existing named c… (`r4-clarity-rustlib-2`) | fixed |
| 109 | 30 | low | Code clarity | overlord-core/src/state.rs:376-380 (api_port); overlord-core/src/guard/rules/channels.rs:… | Misleading name / type: api_port returns a String, and the default is… (`r4-clarity-rustlib-4`) | partly fixed: name `api_port` kept (held upgrade/run.rs imports it), String return kept (… |
| 110 | 30 | low | Code clarity | web/src/components/ui/animated-list.tsx:333,338,379,392; web/src/features/asks/AskDialog.… | Magic seconds-to-milliseconds conversion repeated (`r4-clarity-web-3`) | fixed |
| 111 | 30 | low | Code clarity | web/src/components/ImageViewer.tsx:76; web/src/features/theme/ThemeSection.tsx:71 | Duplicated blob-URL revoke delay literal (`r4-clarity-web-4`) | fixed |
| 112 | 30 | low | Code clarity | web/src/features/usage/ForecastPlot.tsx:64; web/src/features/usage/UsageLine.tsx:35; web/… | Inline clamp expressions with differing argument order (`r4-clarity-web-6`) | partly fixed: sites outside my files left |
| 113 | 30 | low | Appropriate complexity | crates/overlord/src/api/gate.rs: gate (l.59-~156, ~98 lines) | Large middleware mixing auth routing, allowlist, audit and CSRF per p… (`r4-complex-api-2`) | fixed |
| 114 | 30 | low | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: exited (l.1178-1252, 74 lines, 6 params incl… | Exit handler with a long if/else-if state ladder and in-place state s… (`r4-complex-api-4`) | deferred: own ticket |
| 115 | 30 | low | Appropriate complexity | crates/overlord/src/rpc/supervisor/mod.rs: load_stored (l.546-~640, 94 lines) | Long load routine with embedded filter closure side effects (`r4-complex-api-6`) | partly fixed: the reap and install phases are still inline |
| 116 | 30 | low | Appropriate complexity | crates/overlord/src/isolation/spawner.rs: spawn (l.186-244) | Function with 10 parameters, lint suppressed (`r4-complex-api-10`) | partly fixed: run_leaf is unchanged (not verified, and it is cli/mod.rs's dispatcher) |
| 117 | 30 | low | Appropriate complexity | crates/overlord/src/secrets/store.rs: SecretStore::write_on (line 283), record (line 243)… | Data-clump parameter lists (7-8 params) with a lint suppression (`r4-complex-daemon-13`) | partly fixed: vigie/handoff.rs `hand_off` belongs to another package |
| 118 | 30 | low | Appropriate complexity | crates/overlord/src/swarm/fallback.rs:485-585 Run::handle | Repeated nested construct inside long method (`r4-complex-orch-8`) | fixed |
| 119 | 30 | low | Appropriate complexity | crates/overlord/src/rpc/agent_commands.rs:159-284 AgentCommand::parse | Flat dispatch with repeated per-arm validation (`r4-complex-orch-10`) | partly fixed: `kind()` keeps its own match (compiler-checked exhaustive over the enum; th… |
| 120 | 30 | low | Appropriate complexity | crates/overlord-core/src/guard/shell.rs:481 nesting (L481-560) | Long function with nested state machine (`r4-complex-rustlib-8`) | fixed |
| 121 | 30 | low | Appropriate complexity | crates/overlord-core/src/guard/rules/git.rs:1054 orchestrator_push (L1054-1128+) and :834… | Long functions in git rule set, 10-field guard conditions (`r4-complex-rustlib-9`) | fixed |
| 122 | 30 | low | Appropriate complexity | web/src/features/processes/RowActions.tsx RowActions (lines 60-238) | Nested conditional chains repeated on one discriminant (`r4-complex-web-4`) | fixed |
| 123 | 30 | low | Dead code and unused artifacts | crates/overlord/src/session_access.rs lets_skill_through (lines 96-102) and DOCUMENTALIST… | Unreferenced exports kept as a test oracle; constant duplicated by a … (`r4-dead-daemon-2`) | fixed |
| 124 | 30 | low | Dead code and unused artifacts | crates/overlord/src/node/replica.rs: generated_list (l.107-110), Restored (l.553), diverg… | Half-built replica travel pipeline: snapshot ops never sent, artifact… (`r4-dead-node-2`) | partly fixed: documented as protocol-only; no deletion |
| 125 | 30 | low | Dead code and unused artifacts | crates/overlord/src/store/sessions.rs: add_worker (lines 706-720) | Test-only helper compiled into the production build (unused export) (`r4-dead-orch-1`) | fixed |
| 126 | 30 | low | Dead code and unused artifacts | crates/overlord/src/store/tokens.rs: mint_session_token (lines 94-99) | Test-only helper compiled into the production build (unused export) (`r4-dead-orch-2`) | fixed |
| 127 | 30 | low | Design principle adherence | crates/overlord/src/omp.rs:309-327 io_error, write_if_changed | SRP / misplaced generic helpers: filesystem utilities io_error and wr… (`r4-design-daemon-5`) | fixed |
| 128 | 30 | low | Design principle adherence | crates/overlord-core/src/guard/mod.rs::record_spent (l.557-559) -> record_protected_pushe… | Unnecessary indirection (KISS): forwarding wrapper (re-report of r3-d… (`r4-design-rustlib-5`) | fixed |
| 129 | 30 | low | Design principle adherence | web/src/features/inbox/filters.tsx (FilterValues l.49-91, FilterMenu l.101-) vs web/src/f… | Duplicated logic (DRY): the inbox's filter menu re-implements the sha… (`r4-design-web-2`) | fixed |
| 130 | 30 | low | react-architecture | web/src/features/chat/{AskCard.tsx:223,Composer.tsx:106,Group.tsx:45,Message.tsx:163,Thin… | Rule 24: hand-written React.memo blanket while React Compiler is enab… (`r4-react-arch-2`) | declined: dropping memo needs a Profiler check and parents (Transcript, SessionChat, Pend… |
| 131 | 30 | low | State management | crates/overlord/src/guard/facts.rs: thread_local ASKED (l.297-300), forget (l.304), fetch… | Mutable global (thread-local memo) with a manual reset at only one en… (`r4-state-api-2`) | declined: behaviour change |
| 132 | 30 | low | State management | crates/overlord/src/guard/facts.rs: static PROTECTED (l.52-53), protected_of (l.61-79), p… | Process-wide cache split across two public functions the caller must … (`r4-state-api-3`) | fixed |
| 133 | 30 | low | State management | crates/overlord/src/processes/runner.rs: run_admitted (l.545-600) | Hand-rolled shared flags around a detached watcher thread (`r4-state-daemon-7`) | ticket: quality-r4-minor-bugs (behaviour change: the race fix changes when output is repo… |
| 134 | 30 | low | State management | crates/overlord/src/merge/land.rs lines 508-530, 643-665, 712-730, 946-965, 1070-1085, 11… | Slot state transitions written as raw SQL outside the slots state-mac… (`r4-state-orch-2`) | fixed |
| 135 | 30 | low | State management | crates/overlord-core/src/guard/rules/context.rs ShellDefs::positional (l.178) vs Ctx::pos… | Duplicated mutable source of truth (`r4-state-rustlib-3`) | fixed |
| 136 | 28 | low | Architecture coherence | crates/overlord/src/mimic/node_keys.rs: enroll (l.29-68), revoke_key (l.75-~100); crates/… | Circular dependency / misplaced orchestration (node enrollment) (`r4-arch-node-4`) | declined: wide move |
| 137 | 28 | low | Appropriate complexity | crates/overlord-core/src/guard/rules/gh.rs:311 api (L311-388) | Long function with many early returns across abstraction levels (`r4-complex-rustlib-10`) | fixed |
| 138 | 25 | low | Architecture coherence | crates/overlord/src/vigie/events.rs:32-35 (use crate::api::schema::{VigieEventResult, Vig… | Leaky abstraction: the Vigie webhook domain module answers in HTTP st… (`r4-arch-daemon-3`) | deferred: own ticket |
| 139 | 25 | low | Architecture coherence | crates/overlord/src/node/offline.rs: upgrade_failure_notice (l.437-447), tell_upgrade_fai… | Misplaced responsibility (upgrade failure reporting in the offline mo… (`r4-arch-node-6`) | fixed |
| 140 | 25 | low | Architecture coherence | crates/overlord/src/rpc/backend.rs:23 (pub type BoxFuture); swarm/tickets.rs:16 (pub type… | Misplaced shared types: crate-wide future alias owned by rpc backend,… (`r4-arch-orch-7`) | partly fixed: importers outside this package still reach `BoxFuture` through the `rpc::ba… |
| 141 | 25 | low | Architecture coherence | crates/overlord/src/swarm/mod.rs:1-58 (52 flat `pub mod`); largest part_edit.rs 1665, wai… | Flat oversized module with a stale map (re-report of arch-orch-6; swa… (`r4-arch-orch-8`) | partly fixed: module doc rewritten as a family map; the file moves into sub-modules decli… |
| 142 | 25 | low | Architecture coherence | web/src/features/asks/WorkspacePage.tsx:1-8; web/src/components/panel/PanelPage.tsx (askD… | Shared page shell owned by a feature: asks/WorkspacePage is a fan-in … (`r4-arch-web-2`) | declined: no behaviour-preserving fix (see verification) |
| 143 | 25 | low | Code clarity | crates/overlord/src/api/http.rs:26,53,62,65,171,273,340; api/files.rs:76,171,605; api/rou… | Misleading docs: items defined by their removed TypeScript ancestor (… (`r4-clarity-api-5`) | fixed |
| 144 | 25 | low | Code clarity | crates/overlord/src/plugins/api.rs:~220-232 (workspace-key check then `let key = grants::… | Inconsistent terminology: `key` means two different things, shadowed … (`r4-clarity-daemon-3`) | partly fixed: api/routes/plugins.rs (another package) keeps `key` for the grant key |
| 145 | 25 | low | Code clarity | crates/overlord/src/node/move.rs:1,18,21,23,46,144-146; node/replica.rs:1; node/session.r… | Opaque planning-document codes in code comments (`r4-clarity-node-4`) | fixed |
| 146 | 25 | low | Code clarity | crates/overlord/src/node/node_exec.rs:62 EXEC_ANSWER_GRACE | Magic number inside a named constant (`r4-clarity-node-6`) | fixed |
| 147 | 25 | low | Code clarity | crates/overlord/src/merge/pass.rs: tell (112-228), pr_now (63), read_facts (230), 42 `t.`… | Shadowed names and an uninformative single-letter for the main domain… (`r4-clarity-orch-6`) | fixed |
| 148 | 25 | low | Code clarity | crates/overlord/src/merge/attach.rs:293-456 attach_pr (164 lines); rpc/agent_commands.rs:… | Long procedural function with interleaved concerns (`r4-clarity-orch-9`) | fixed (attach_pr half); AgentCommand::parse declined: not overstated-only, flat match, ot… |
| 149 | 25 | low | Code clarity | overlord-core/src/prompt_doc.rs:~190-205 (PromptDocError::{EmptyText,TagLine}.where_ and … | Cryptic / non-idiomatic identifiers (`r4-clarity-rustlib-5`) | fixed |
| 150 | 25 | low | Code clarity | web/src/features/processes/ProcessesPage.tsx:206,262; web/src/features/schedules/Schedule… | Inline pluralisation duplicated with divergent mechanisms (`r4-clarity-web-5`) | partly fixed: sites outside my files left |
| 151 | 25 | low | Appropriate complexity | crates/overlord/src/api/gate.rs: Guard::run (l.303-~378, ~76 lines) | Single method with several concerns and a 5-way status match (`r4-complex-api-3`) | fixed |
| 152 | 25 | low | Appropriate complexity | crates/overlord/src/rpc/supervisor/mod.rs: watch (l.1302-~1408, 107 lines); rpc/superviso… | Long async fn with multiple lock-scoped phases and early-out error pa… (`r4-complex-api-7`) | deferred: own ticket |
| 153 | 25 | low | Appropriate complexity | crates/overlord/src/guard/session.rs: rule_text (l.312-~388, 76 lines) | Large match returning long literal strings (`r4-complex-api-9`) | fixed |
| 154 | 25 | low | Appropriate complexity | crates/overlord/src/supervisor/stagnation.rs: body (lines 407-498) | Long fn assembling a string via 20+ push calls with nested Option/map… (`r4-complex-daemon-8`) | fixed |
| 155 | 25 | low | Appropriate complexity | crates/overlord/src/mesh_bridge.rs: MeshBridge::deliver (lines 399-485) | Long async method with 6 early-return error paths and a lock-scoped b… (`r4-complex-daemon-11`) | fixed |
| 156 | 25 | low | Appropriate complexity | crates/overlord/src/node/run.rs:151-310 main | Long async main function with several abstraction levels (`r4-complex-node-4`) | declined: finding itself says mostly linear wiring; teardown order is documented inline. |
| 157 | 25 | low | Appropriate complexity | crates/overlord/src/rpc/remote.rs:209-297 RemoteBackend::start | Long function with repeated refusal construction (`r4-complex-orch-7`) | fixed |
| 158 | 25 | low | Appropriate complexity | crates/overlord/src/swarm/status.rs:546-650 status | Long function with repetitive session-row building (`r4-complex-orch-9`) | fixed |
| 159 | 25 | low | Appropriate complexity | crates/overlord/src/merge/land.rs:823-925 land | Long async function mixing read, decide and act (`r4-complex-orch-11`) | fixed |
| 160 | 25 | low | Design principle adherence | crates/overlord-core/src/guard/argv.rs::option_value (l.80-89, used by guard/rules/overlo… | Duplicated logic (DRY): two option_value parsers with the same name i… (`r4-design-rustlib-4`) | partly fixed: renamed apart, not unified (unifying changes edge results, e.g. ["--slug","… |
| 161 | 25 | low | State management | crates/overlord/src/node/session.rs: NodeSessions.{vault,follow,mesh_relay} + set_vault/s… | Two-phase initialisation via set-once OnceLock, late binding silently… (`r4-state-node-2`) | fixed |
| 162 | 25 | low | State management | web/src/features/theme/colourTheme.ts `let started` (line 101) + its start function; web/… | Duplicated module-level once-guard for start-up side effects (`r4-state-web-2`) | fixed |
| 163 | 22 | low | Architecture coherence | crates/overlord/src/node/follow.rs:45 RELEASE; crates/overlord/src/node/link.rs:307 | Misplaced shared constant (central depends on node-side module for it… (`r4-arch-node-7`) | partly fixed: central/node uses done; five foreign sites left |
| 164 | 22 | low | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: wire (l.543-~636, 93 lines) | Function that spawns four tasks via nested closures (`r4-complex-api-5`) | fixed |
| 165 | 22 | low | Appropriate complexity | crates/overlord-core/src/guard/shell.rs:1474 ansi_c | Long escape decoder, ~38 branches (`r4-complex-rustlib-11`) | declined: ansi_c is one cohesive, commented decoder in the guard's parser; the verifier r… |
| 166 | 22 | low | Appropriate complexity | web/src/features/chat/EventLine.tsx EventLine Props (lines 51-205) | High parameter count (`r4-complex-web-8`) | declined: same churn as tooling-2 (5 callers + tests + stories); no behaviour gain. |
| 167 | 22 | low | State management | crates/overlord-core/src/guard/shell.rs BUDGET (l.249-252), tick, clock, deeper, room, pa… | Thread-local ambient state instead of a passed parser context (`r4-state-rustlib-5`) | fixed |
| 168 | 20 | low | Architecture coherence | crates/overlord/src/merge/attach.rs repo_auth:38-47, merge_auth:51-63, read_repo_now:67-8… | Misplaced ownership: crate-wide GitHub auth/repo-read helpers owned b… (`r4-arch-orch-3`) | declined: no behaviour-preserving fix (see verification) |
| 169 | 20 | low | Architecture coherence | web/src/features/chat (AskCard.tsx:11-12, ChatHead.tsx:8-9, Cited.tsx:19, Composer.tsx:28… | Chat feature is a high fan-out hub reaching into 12 sibling features (`r4-arch-web-5`) | declined: no behaviour-preserving fix (see verification) |
| 170 | 20 | low | Architecture coherence | web/src/features/terminal/TerminalView.tsx:95-140 (connect closure, `tries` backoff, new … | Transport logic (WebSocket lifecycle, reconnect/backoff) inside view … (`r4-arch-web-6`) | declined: small shared part, files outside package |
| 171 | 20 | low | Code clarity | crates/overlord/src/upgrade/runtime.rs:114 must, :56 step, :91 bun_in, :298 bun_of; githu… | Cryptic names (`r4-clarity-node-7`) | fixed |
| 172 | 20 | low | Code clarity | crates/overlord/src/merge/slots/views.rs:114 `minutes(f64)->i64` (rounds), rpc/supervisor… | Misleading / colliding names: same helper name, different semantics (`r4-clarity-orch-5`) | partly fixed: doc only |
| 173 | 20 | low | Code clarity | crates/overlord/src/swarm/waiting_on.rs:277 `fn one`, 242 `waiting_on`, 163 `rows` | Uninformative function name for a core derivation (`r4-clarity-orch-7`) | fixed |
| 174 | 20 | low | Code clarity | overlord-core/src/guard/rules/dispatch.rs:920 (read_names: variable names a `read` builti… | Same name for different concepts (`r4-clarity-rustlib-6`) | fixed |
| 175 | 20 | low | Code clarity | overlord-core/src/guard/rules/programs.rs:557 (is_wrapper), EXTRA_WRAPPERS (l.560-590), P… | Long constant tables and a 'wrapper' predicate split by an unexplaine… (`r4-clarity-rustlib-7`) | fixed |
| 176 | 20 | low | Appropriate complexity | crates/overlord/src/config/settings.rs: settings (lines 236-408) | Very long imperative builder with order-by-insertion index arithmetic (`r4-complex-daemon-2`) | fixed |
| 177 | 20 | low | Appropriate complexity | crates/overlord/src/doctor/fix.rs: install_npm (lines 108-202) | Long function with 4 states in one body (validate, check cache, insta… (`r4-complex-daemon-3`) | fixed |
| 178 | 20 | low | Appropriate complexity | crates/overlord/src/ci_main/pass.rs: act_on_failure (lines 229-306) | Function with 3 responsibilities and 3-way nesting; ticket/notify/sta… (`r4-complex-daemon-5`) | deferred: ci-main-restart-pending-lost |
| 179 | 20 | low | Appropriate complexity | crates/overlord/src/secrets/self_service.rs: apply (lines 367-458) | Large transactional closure with 4 nested control levels (`r4-complex-daemon-9`) | fixed |
| 180 | 20 | low | Appropriate complexity | crates/overlord/src/pins_pass.rs: PinsPass::run (lines 70-113) | Deep nesting inside an async boot pass (6 levels) mixing PR and todo … (`r4-complex-daemon-10`) | fixed |
| 181 | 20 | low | Appropriate complexity | crates/overlord/src/processes/runner.rs: run_command (lines 290-371) | Process runner: long fn with select! of five arms and conditional-gua… (`r4-complex-daemon-12`) | deferred: quality-r4-minor-bugs |
| 182 | 20 | low | Appropriate complexity | crates/overlord/src/node/move.rs:960 back (8 params); node/uplink.rs:595 connection (7); … | High parameter counts on internal async fns (`r4-complex-node-5`) | partly fixed |
| 183 | 20 | low | Appropriate complexity | crates/overlord/src/store/task_links.rs:368 insert_pending; merge/train/lifecycle.rs:94 a… | High parameter count suppressed with allow(too_many_arguments) (`r4-complex-orch-5`) | partly fixed: slots::attach takes HeadOf; facts allow given a reason |
| 184 | 20 | low | Appropriate complexity | web/src/components/ui/animated-list.tsx AnimatedItem (lines 285-435) | Long function / many imperative effects in one component (`r4-complex-web-5`) | fixed |
| 185 | 20 | low | Appropriate complexity | web/src/features/chat/useStickToBottom.ts useStickToBottom layout effect (lines 79-185) | Long effect with many listeners (`r4-complex-web-6`) | fixed |
| 186 | 20 | low | Design principle adherence | crates/overlord/src/rpc/backend.rs trait Backend: node_of (L81), nodes (L87), links (L92)… | Interface segregation gap: the session Backend trait still carries no… (`r4-design-orch-3`) | declined: deliberate design, cross-package churn |
| 187 | 20 | low | Design principle adherence | web/src/features/settings/PluginsPane.tsx (TextField l.379-429, SettingRow l.431-474) vs … | Duplicated logic (DRY): plugin settings get their own switch/choice/t… (`r4-design-web-3`) | declined: no behaviour-preserving fix (see verification) |
| 188 | 20 | low | react-core | web/src/components/panel/PanelPage.tsx lines 67-85 (`replied` state and the [project, ask… | RC-04/RC-12: Effect prunes state that render could derive (`r4-react-core-3`) | fixed |
| 189 | 20 | low | react-tooling | web/src/features/plugins/kit/bridgeCore.ts: session-event handler in the onFrame map (lin… | Rule 4/5: cross-frame data cast to a type without the runtime check i… (`r4-react-tooling-1`) | fixed |
| 190 | 20 | low | react-tooling | web/src/features/chat/EventLine.tsx: Props (lines 10-44) and EventLine (lines 51-72) | Rule 7: dependent and mutually exclusive props modelled as independen… (`r4-react-tooling-2`) | declined: a discriminated-union Props (body xor wraps) breaks EventLine.stories.tsx `sati… |
| 191 | 20 | low | State management | crates/overlord/src/mesh.rs: type Pending (l.83) and crates/overlord/src/mesh_bridge.rs: … | Duplicated shared-state type aliases (`r4-state-daemon-8`) | partly fixed: the `Tail` half is deferred: quality-r4-minor-bugs (processes/runner.rs is … |
| 192 | 20 | low | State management | crates/overlord-core/src/state.rs LOG_SINK, set_log_sink, log_sink (l.253-269) | Hidden side effect / thread-local ambient routing (`r4-state-rustlib-2`) | declined: no behaviour-preserving fix (see verification) |
| 193 | 20 | low | State management | web/src/features/asks/AskDialog.tsx type Frame (lines 351-356), AskDialog frame/leaving (… | Mutable ref bag written across parent/child components (`r4-state-web-3`) | declined: the child-unmount-before-parent-layout-effect commit order and the StrictMode g… |
| 194 | 18 | low | Appropriate complexity | crates/overlord/src/config/settings.rs: finish, set_setting, plan_set (lines 593-690), pl… | Seven-parameter write path repeated over a (db, env, key, id) data cl… (`r4-complex-daemon-6`) | partly fixed: the loop-carried flags are gone; the (db, env, key, id) Target struct is no… |
| 195 | 15 | low | Architecture coherence | crates/overlord/src/api/mod.rs:370 (crate::cli::enroll::enroll_host); crates/overlord/src… | Inverted layering: the API bootstrap calls a CLI verb module (`r4-arch-api-6`) | deferred: held by #175 |
| 196 | 15 | low | Architecture coherence | crates/overlord/src/merge/ci.rs record_override:172-180 (UPDATE merge_slot SET ci_overrid… | Leaky ownership: merge_slot columns written outside merge/slots (rema… (`r4-arch-orch-6`) | partly fixed: repo_moves left |
| 197 | 15 | low | Code clarity | crates/overlord/src/swarm, merge, rpc, store (157 `s: &Swarm` parameters, e.g. swarm/reco… | Cryptic names: one-letter parameter for the central context type (`r4-clarity-orch-1`) | declined: renaming `s: &Swarm` across ~157 signatures in swarm/merge/rpc/store (several i… |
| 198 | 15 | low | Code clarity | crates/overlord/src/swarm, merge, store, rpc: 637 `key: &str` parameters (e.g. store/tick… | Inconsistent terminology / cryptic name: bare `key` for the workspace… (`r4-clarity-orch-2`) | declined: `key: &str` for the workspace key is the dominant, consistent convention; renam… |
| 199 | 15 | low | Code clarity | overlord-node-proto/src/vault.rs:17-29 (GRANT_MIN_S, GRANT_DEFAULT_S, GRANT_MAX_S, APPROV… | Inconsistent naming of unit-suffixed constants (`r4-clarity-rustlib-3`) | declined: the `_S` suffix mirrors the wire fields it bounds (`timeout_s`, `duration_s`), … |
| 200 | 15 | low | Code clarity | web/src/features/sessions/columns.tsx:419-533; web/src/features/inbox/columns.tsx:244-304… | Unexplained numeric column widths in column definitions (`r4-clarity-web-8`) | partly fixed: roles/schedules columns left |
| 201 | 15 | low | Appropriate complexity | web/src/features/chat/Composer.tsx Props (lines 54-84) | High parameter count / data clump (`r4-complex-web-2`) | declined: no behaviour-preserving fix (see verification) |
| 202 | 15 | low | Appropriate complexity | web/src/components/SandboxFrame.tsx SandboxFrame; web/src/features/chat/ApprovalShell.tsx… | High parameter count (`r4-complex-web-9`) | partly fixed: ApprovalShell takes `command {label, text}` and `answer {open, deciding, ap… |
| 203 | 15 | low | Design principle adherence | web/src/features/dock/Dock.tsx (ResizeHandle l.48-~110) vs web/src/features/table/ResizeH… | Duplicated logic (DRY): two hand-rolled ARIA window-splitter resize h… (`r4-design-web-4`) | declined: shallow duplication |
| 204 | 15 | low | react-tooling | web/src/features/chat/navigator/Contents.tsx: line rows render (lines 276-309) | Rule 9: legacy cloneElement used to add children to an element built … (`r4-react-tooling-3`) | fixed |
| 205 | 15 | low | State management | crates/overlord/src/omp.rs: static READY (l.222-223), ready() (l.226), refresh_readiness … | Health state held in a module-level global instead of the daemon's co… (`r4-state-daemon-5`) | declined: no behaviour-preserving fix (see verification) |
| 206 | 15 | low | State management | crates/overlord/src/swarm/hung.rs hung_idle (lines 433-498) and hung_all (lines 503-532) | Daemon-lifetime episode map never pruned for sessions that no longer … (`r4-state-orch-4`) | fixed |
| 207 | 12 | low | Code clarity | crates/overlord/src/store/task_links.rs (module doc lines 1-9), store/tickets.rs:2, merge… | Inconsistent terminology: ticket / subject / task for the same entity (`r4-clarity-orch-3`) | partly fixed: doc comments only |
| 208 | 12 | low | Appropriate complexity | web/src/components/ImageViewer.tsx Viewer (lines 170-396) | Long function (`r4-complex-web-7`) | partly fixed: `useFullscreenSync` extracted; gesture hook and ViewerBar left (they share … |
| 209 | 12 | low | State management | crates/overlord/src/swarm/worktree.rs REPO_LOCKS / repo_lock (lines 31-41) | Process-global mutable singleton outside the Swarm composition root (`r4-state-orch-5`) | fixed |
| 210 | 10 | low | Appropriate complexity | crates/overlord/src/daemon/compose.rs: boot_passes (lines 247-358) | Long single-purpose registry fn of repeated 4-line statements (`r4-complex-daemon-7`) | fixed |
| 211 | 10 | low | Dead code and unused artifacts | web/src/features/dock/DockProvider.tsx useDockCites (l.244-246; module doc l.7) | Exported hook with no caller outside its own module (`r4-dead-web-2`) | deferred: held by #175 |

### One defect, several lenses

- `r4-design-api-3` (the poison-tolerant lock helper bypassed) also reported as `r4-design-daemon-4`, `r4-state-daemon-4`, `r4-clarity-node-2`, `r4-design-node-3`.
- `r4-design-daemon-1` (two atomic file writers) also reported as `r4-state-daemon-3`.
- `r4-arch-orch-1` (merge/land.rs writing slot state with raw SQL) also reported as `r4-state-orch-2`.
- `r4-arch-rustlib-1` (overlord-core state.rs mixing concerns) also reported as `r4-design-rustlib-3`.
- `r4-arch-node-1` (node Links::take) also reported as `r4-complex-node-1`, `r4-clarity-node-3`.
- `r4-complex-orch-1` (merge attach_pr) also reported as `r4-clarity-orch-9`.
- `r4-clarity-daemon-5` (daemon serve()) also reported as `r4-complex-daemon-1`.

## Findings in detail

### `r4-complex-daemon-4` — Orchestration function mixing decision logic, side effects and state mutation across 6 outcomes

- **Category**: Appropriate complexity
- **Pattern**: Orchestration function mixing decision logic, side effects and state mutation across 6 outcomes
- **Location**: crates/overlord/src/ci_main/pass.rs: ci_main (lines 466-559)
- **Evidence**: 94 lines; 4 early returns plus a 5-arm `match decide(..)` whose arms each log, mutate `state` and return a different CiOutcome; the stale-head branch inlines a 20-line message and a notice build; `if let ... && let` let-chains nest 3 conditions (`head_is_stale`, `already_cut_release`, restarted pending). State is saved in 4 separate places (3 early-return paths plus the end) with `state.save(deps.state_file)?`.
- **Verification**: BUG: the implicit save invariant is already broken. pass.rs:514-518 sets pending_seen in memory when the restarted head is Running; decide.rs:49 maps Running to Decision::Idle; pass.rs:521 returns Idle without state.save, so the flag is lost and the next pass reloads state from disk (pass.rs:469, state.rs:89). When the run's links carry no attempt (attempt 0, decide.rs:37-42), a later Red on the same run id gives after_restart=false with restarted set, so decide.rs:49 returns Idle forever: a red main after its restart is never ticketed or told. Fix in pass.rs only (save before the Idle/Green returns, or single save point); it intentionally changes this buggy outcome.
- **Impact**: Easy to add an outcome and forget to save state on its early-return path (3 of the 4 returns of Idle/Green skip it deliberately, but the invariant is implicit).
- **Refactor direction**: Extract `tell_stale_head(deps, commit, state) -> Result<CiOutcome>` and `act_on_cut_release(..)`; make `ci_main` a `let outcome = step(..)?; state.save(); Ok(outcome)` with the Idle/Green exits returned before the save by an enum, so the save is in one place.
- **Severity & priority**: High · priority 85 · confidence 0.8
- **Status**: ticket: ci-main-restart-pending-lost

### `r4-clarity-web-1` — Duplicated helper under two names

- **Category**: Code clarity
- **Pattern**: Duplicated helper under two names
- **Location**: web/src/features/chat/turn.ts spanOf (lines 13-23) vs packages/core/src/chat/fold.ts span (line 425-435)
- **Evidence**: Both bodies are identical: Math.max(0, Math.round(ms/1000)), the same s<60 / m<60 branches and the same `${m}m ${s % 60}s` / `${h}h ${m}m` formats. TargetLine.tsx uses spanOf; core/sessions/ciProgress.ts uses span. core/time.ts holds a third duration formatter (spanShort).
- **Verification**: web/src/features/chat/turn.ts:13-24 spanOf and packages/core/src/chat/fold.ts:425-436 span have identical bodies and identical doc comments. TargetLine.tsx:71 is the only caller of spanOf. Deleting spanOf and importing span from @overlord/core/chat/fold gives the same output. This is duplicated logic in 2 places, so medium.
- **Impact**: A fix to the 'whole seconds, two largest units' format has to be made in two places; a reader sees two names for one concept (span / spanOf) plus spanShort.
- **Refactor direction**: Delete spanOf in turn.ts and import span from @overlord/core/chat/fold (or move it next to spanShort in core/time.ts and import it from both callers).
- **Severity & priority**: Medium · priority 70 · confidence 0.97
- **Status**: fixed

### `r4-design-web-1` — Duplicated logic (DRY): clipboard write spelled three times, two copies missing the non-secure-context guard

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): clipboard write spelled three times, two copies missing the non-secure-context guard
- **Location**: web/src/lib/copy.ts (copyText l.11-13, useCopy.copy l.31-38); web/src/features/inbox/followupBodies.tsx (tellSent l.26-37)
- **Evidence**: copyText guards `navigator.clipboard?.writeText(text) ?? Promise.reject(new Error("no clipboard"))` and its doc says this exists because a page that is not a secure context has no clipboard. useCopy in the same file (l.33) and tellSent in followupBodies.tsx (l.33) both call `navigator.clipboard.writeText(text)` directly. useCopy backs CopyText.tsx, FilePanel.tsx, notify/Details.tsx, Markdown.tsx and Note.tsx; copyText is used only by Note.tsx:223 and PromptPieces.tsx:173.
- **Verification**: BUG: copyText at web/src/lib/copy.ts:11-13 guards with `navigator.clipboard?.writeText(...) ?? Promise.reject(...)`. useCopy.copy (copy.ts:34) and tellSent (followupBodies.tsx:33) call `navigator.clipboard.writeText` with no guard. Where there is no clipboard, the call throws a TypeError synchronously in the click handler. The rejection branch never runs, so no failure notice appears. useCopy backs CopyText, Markdown, Note, FilePanel and Details. Routing both callers through copyText(text).then(...) gives the same result in a secure context and fixes the non-secure case. Neither file is off-limits.
- **Impact**: In a non-secure context, `navigator.clipboard` is undefined. The unguarded copies throw a TypeError synchronously inside the click handler, so the `.then` failure branch never runs: the user gets no 'couldn't be copied' notice (useCopy) and no 'failed' follow-up notice (tellSent). The guard that copy.ts documents covers only 2 of the 8 callers.
- **Refactor direction**: Make useCopy.copy and tellSent call copyText(text).then(...), so every clipboard write goes through the one guarded function. Behaviour stays the same in secure contexts.
- **Severity & priority**: Medium · priority 70 · confidence 0.9
- **Status**: ticket: quality-r4-minor-bugs (behaviour change: the guarded copy shows a failure notice instead of throwing)

### `r4-clarity-api-2` — Magic strings: pane status words "idle" / "working" / "blocked" produced in one place and matched as literals across the daemon

- **Category**: Code clarity
- **Pattern**: Magic strings: pane status words "idle" / "working" / "blocked" produced in one place and matched as literals across the daemon
- **Location**: crates/overlord/src/session_host.rs:213-223 (status_word), SessionPane.status: Option<String> (:42)
- **Evidence**: status_word returns `Some("blocked")`, `"idle"` or `"working"`, and RpcHost::status stores the result as `Option<String>` (session_host.rs:326). Production consumers match the retyped literals: mcp_auth/pass.rs:205 `== Some("idle")`, reviewer/held.rs:72,78, swarm/dispatch.rs:260, swarm/fallback.rs:644,715 `Some("idle" | "blocked")`, swarm/hung.rs:398,407, swarm/idle.rs:153. No enum or constant ties them to status_word.
- **Verification**: status_word (session_host.rs:213-223) returns &'static str stored as Option<String> (:326), and the literals are re-typed in mcp_auth/pass.rs:205, reviewer/held.rs:72,78, swarm/dispatch.rs:260, fallback.rs:644,715, hung.rs:398,407, idle.rs:153,163, reconcile.rs:116, restart.rs:261, start.rs:187, stop.rs:108, sweeper/pass.rs:242. Duplicated stringly-typed contract across 10+ files driving dispatch/hang decisions; no current mismatch, so not a bug. An enum with as_str keeps wire/log text identical.
- **Impact**: The status words drive dispatch, hang detection, fallback and reviewer decisions. A spelling change in status_word or one typo in a consumer compiles cleanly, and the branch silently never matches (for example, a session would never count as idle for dispatch).
- **Refactor direction**: Add a `PaneStatus { Idle, Working, Blocked }` enum with `as_str` for the wire and logs, return it from status_word, type `SessionPane.status` as `Option<PaneStatus>`, and use `matches!` on variants in the consumers. Behaviour stays the same.
- **Severity & priority**: Medium · priority 60 · confidence 0.9
- **Status**: partly fixed: SessionPane.status stays `Option<String>`, and swarm/reviewer/mcp_auth still compare literals (those files belong to other packages)

### `r4-complex-node-1` — Long function with very high cyclomatic complexity (one frame dispatcher doing sequence, replay and per-body handling)

- **Category**: Appropriate complexity
- **Pattern**: Long function with very high cyclomatic complexity (one frame dispatcher doing sequence, replay and per-body handling)
- **Location**: crates/overlord/src/node/link.rs:1123-1445 Links::take
- **Evidence**: 322 lines; ~54 decision points (grep of if/match/for/&&/||/arms); nesting reaches 5 levels (match frame.body -> Body::Hello -> if hello.majors -> if behind -> if let Some(relay)); mixes decode, node-identity check, replay/seq window, the Hello version/behind logic, Load failure telling, Error code routing, Event/Approval/Exec/Session/Vault/Irc dispatch and the post-lock NodeMoved publish, all while holding the nodes lock.
- **Verification**: Links::take spans crates/overlord/src/node/link.rs:1123-1445 (~320 lines): guard, decode, node check, replay/seq window (1176-1199), then a large match on frame.body starting at 1203 with nested Hello/behind/relay logic (1204-1230). No failing path exists: the nodes lock is dropped before the db lock is taken to publish NodeMoved (~1432-1440), and send_on under the lock is the existing design. So this is a complexity cost (CC well above 15), not High. Extracting per-Body handlers that return (moved, next) preserves behaviour.
- **Impact**: Untestable per frame type except through the whole function; any new Body variant edits this one 300-line match under a held lock; easy to publish or send while locked.
- **Refactor direction**: Keep take as: guard (conn/generation), decode, identity and seq checks; extract each Body arm into a named handler (on_hello, on_load, on_error, on_event, on_approval ...) taking (&mut Link, ...) and returning a small outcome (moved, next). Behaviour-preserving.
- **Severity & priority**: Medium · priority 60 · confidence 0.9
- **Status**: declined: splitting Links::take/serve/check (frame dispatch under the nodes lock, handshake security code) is a multi-hour behaviour-sensitive refactor; names were improved (r4-clarity-node-3)

### `r4-arch-api-1` — Inverted layering: the session-role domain concept lives in the CLI's MCP tool table

- **Category**: Architecture coherence
- **Pattern**: Inverted layering: the session-role domain concept lives in the CLI's MCP tool table
- **Location**: crates/overlord/src/cli/tools.rs: enum Role l.24-95 (Role::of, Role::instructions), tool_for l.653, tool_name l.371; importers api/routes/commands.rs:32,746, api/routes/mcp.rs:26,157, api/routes/prompts.rs:28, api/routes/role_access.rs:19, api/system_prompt.rs:589,634,672, guard/session.rs:31,68, guard/host.rs:24, guard/node_exec.rs:28, cli/credential.rs:28,68-69, swarm/assembly.rs:16,39-40, prompts/mod.rs:517
- **Evidence**: `Role` (Main/Builder/Documentalist/Reviewer/Orchestrator/Sweeper) and its mapping from `Profile` (`Role::of`) are defined in cli/tools.rs, the module whose doc says it is 'one curated table over the verb tree' for MCP. 11 non-tools modules across 4 layers import it: the HTTP routes, the system-prompt builder (model instructions via Role::instructions), the host guard (guard/session.rs:68 derives the guarded session's role), the swarm domain (swarm/assembly.rs:39 wraps it as `tool_role`), and an authorization rule (cli/credential.rs:69 refuses a credential grant unless Role::Builder|Main). Round-1 arch-orch-4 reported the swarm part, deferred while cli/tools.rs was held; it is now free and the dependency has spread to guard and api.
- **Verification**: Role, Role::of and Role::name are defined in cli/tools.rs:26-55, the MCP tool table, and imported by api/routes/commands.rs:32, api/routes/mcp.rs:26, api/system_prompt.rs:589/634/672, guard/session.rs:31, swarm/assembly.rs:16, prompts/mod.rs:517 and cli/credential.rs:28, where an authorization rule uses it (credential.rs:69-70). Domain/guard/api code depending on the CLI presentation module is a real layering inversion. Moving Role/of/name next to crate::profile::Profile and repathing imports is behaviour-preserving; several importers also use tool_for/for_role, so those edges stay.
- **Impact**: Domain, guard and HTTP code depend on the CLI's MCP presentation table; a change to the tool table (or moving MCP out of cli) touches 11 files in 4 subsystems, and a security decision (credential grants) is keyed on a type whose stated purpose is narrowing tool lists.
- **Refactor direction**: Move `Role`, `Role::of` and `Role::name` into a domain module next to `crate::profile::Profile` (e.g. crate::profile::Role or crate::role); keep the tool TABLE, tool_for/tool_name and `instructions` in cli/tools.rs importing it. Update importers to the new path; behaviour unchanged.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `r4-arch-daemon-2` — Inverted layering + shotgun surgery: the approval policy is keyed by hand-typed CLI verb-path strings and depends on cli::Inputs (re-report of r2-arch-daemon-3; cli/mod.rs, cli/access.rs, cli/tools.rs are no longer off-limits)

- **Category**: Architecture coherence
- **Pattern**: Inverted layering + shotgun surgery: the approval policy is keyed by hand-typed CLI verb-path strings and depends on cli::Inputs (re-report of r2-arch-daemon-3; cli/mod.rs, cli/access.rs, cli/tools.rs are no longer off-limits)
- **Location**: crates/overlord/src/approvals.rs:19 (use crate::cli::Inputs), :37-57 needs_approval, :89 digest; consumer crates/overlord/src/cli/mod.rs:751-862 (approvals::Call, needs_approval, gate)
- **Evidence**: approvals.rs owns the user_approvals rows, digests and lapses, yet imports crate::cli::Inputs and decides which verbs need the user's yes with `match path { "merge admin ask" | "merge push ask" | "merge approve" | "rule set" | "prompt set" | "config set" | "secret set" | "cron add" ... }` on string literals. The same verb paths are spelled again in cli/access.rs::access_of (l.26+ match on path strings) and in each verb's registry entry; cli/mod.rs (the dispatcher) imports approvals back, so approvals<->cli form a cycle. Nothing ties the literals to the registry: a renamed verb compiles and needs_approval silently returns None.
- **Verification**: approvals.rs:19 imports crate::cli::Inputs, and digest at approvals.rs:89 takes it. needs_approval at approvals.rs:37-57 matches hand-typed verb paths such as "merge admin ask" and "cron add", and the same literals are repeated in cli/access.rs:85,202-205, cli/tools.rs:228 and each registry.set. cli/mod.rs:751-862 calls back into approvals, which closes the cycle. Nothing ties the literals to the registry: the only guard is the test at approvals.rs:509-540, which pins the same strings, so renaming a verb would silently drop its approval gate. This is a latent security-relevant risk, not a present BUG, because every listed verb exists today. Carrying the approval reason on the registry entry is behaviour-preserving and needs no off-limits file.
- **Impact**: Adding or renaming a verb that acts for the user means editing the verb, the access table and approvals.rs in step by string equality; a missed edit silently removes the approval gate for that verb (security-relevant), and approvals cannot be tested without CLI types.
- **Refactor direction**: Carry the approval reason on the verb's registry entry next to its access class, so cli/mod.rs reads `verb.approval` and approvals.rs keeps only rows, gate and digest; have digest take a small approvals-owned input struct (stdin and file bytes) instead of cli::Inputs.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: partly fixed: the verb-path table stays in approvals.rs (moving the reason onto every registry entry touches every verb file of other packages)

### `r4-arch-orch-1` — Leaky abstraction / shotgun surgery: slot state machine and head adoption written with raw SQL outside merge/slots (land.rs, newly free)

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction / shotgun surgery: slot state machine and head adoption written with raw SQL outside merge/slots (land.rs, newly free)
- **Location**: crates/overlord/src/merge/land.rs adopt_update:508-529, adopt_renumber:643-673, note_step:757-765, update:~948, send_back:1066-1093 (state='preparing'), blocked:1125-1140 (state='ready', called_ts=NULL); vs merge/slots/transitions.rs set_state:141-159, set_head:221-229, move_head:232-239
- **Evidence**: land.rs issues 8 raw `UPDATE merge_slot` statements (rg: lines 510, 645, 715, 759, 948, 1072, 1131 plus the adopt head write), two of them state transitions (called->preparing at 1072, called->ready at 1131) and two head adoptions, all guarded by the literal `state='called' AND head_sha=?`. merge/slots/transitions.rs owns these transitions (set_state, set_head) and round 2 (r2-arch-orch-1) moved train.rs's equivalent writes into slots for exactly this reason; land.rs was off-limits then and is the remaining copy. The slots module has no 'transition only if still called on head X' helper, so land re-implements one 8 times.
- **Verification**: land.rs has 7 raw `UPDATE merge_slot` statements (510, 645, 715, 759, 948, 1072, 1131), including the state transitions called->preparing (1072) and called->ready clearing called_ts/expires_ts (1131), guarded by `state='called' AND head_sha=?`. The owner, slots/transitions.rs set_state:149, writes state with no such guard and touches no call columns, so the transition rules exist in two places with diverging column resets. A move into guarded slots helpers with identical SQL inside the same db.tx keeps behaviour and event order; land.rs is not off-limits.
- **Impact**: A change to what leaving `called` means (a column reset such as called_ts/expires_ts/reviewer, a new updated_ts rule, a renamed state) must be repeated across slots/transitions.rs and 8 SQL strings in land.rs; the copies already differ (send_back keeps called_ts/expires_ts, blocked clears them, set_state touches neither).
- **Refactor direction**: Add to merge/slots/transitions.rs a guarded `set_state_if_called(db, slot, state, note, clear_call, now) -> bool` and `adopt_called_head(db, slot, new_head, expires, note, drop_reviewer, now) -> bool` with the same SQL (incl. the `state='called' AND head_sha=?` guard); have land.rs call them and keep only GitHub/decision logic.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `r4-dead-node-1` — Production lease-check chain reached only from tests; the documented central authority never runs

- **Category**: Dead code and unused artifacts
- **Pattern**: Production lease-check chain reached only from tests; the documented central authority never runs
- **Location**: crates/overlord/src/node/lease.rs: check (l.308-316), check_op (l.318-321), LeaseError::to_refusal (l.131-143), LeaseRefusal::code (l.67-75), LeaseRefusal::NotLive (l.63-64)
- **Evidence**: rg -w check_op/to_refusal across crates/ finds only the definitions and node/lease/tests.rs (l.19,112,125,128,189,113,191). lease::check is called only by check_op (l.320); LeaseRefusal::code only by to_refusal; NotLive is built only in check (l.312). rg 'lease::' in production finds only move.rs using current/acquire/release. Yet the EpochFloor doc (l.323-325) says 'the central's [`check_op`] is the authority', and the module doc (l.3-4, 7) says every op's epoch is checked by [`check`]. The only OpBody built in production (node/approval.rs:554-558) hard-codes `epoch: 0` ('No lease exists before replica leases (plan T8): the node checks no epoch yet') although move.rs:892-919 now acquires and releases leases.
- **Verification**: check/check_op (lease.rs:310-321), LeaseError::to_refusal (lease.rs:133) and LeaseRefusal::code (lease.rs:68) have no non-test callers; rg finds only lease/tests.rs:19,112-128,189-191. The module doc (lease.rs:3-7) and EpochFloor doc (lease.rs:324) present check_op as the central's authority, but the only production op is approval.rs:554-557 with epoch 0 and a stale 'before replica leases (plan T8)' comment. Minor evidence error: NotLive is also built in production at lease.rs:285, so that variant is not dead. Not a runtime bug; correcting the docs and comment is behaviour-preserving, and deleting the functions would delete tests.
- **Impact**: About 40 lines of pub API plus a refusal variant are kept compiling and tested while no production path calls them; the docs describe a central-side epoch check that never runs, so a reader auditing replica-write safety believes a guard exists that does not. The stale 'before replica leases (plan T8)' comment adds to the confusion.
- **Refactor direction**: Either wire check_op into the central's op send path (with to_refusal for the answer) or delete check, check_op, to_refusal, LeaseRefusal::code and NotLive and correct the module and EpochFloor docs to say ops carry NO_LEASE today. Deleting them changes no behavior.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: partly fixed: docs corrected; functions kept

### `r4-design-api-1` — Duplicated logic (DRY): who-may-revoke-whose authority rule copied between admin and push revoke verbs

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): who-may-revoke-whose authority rule copied between admin and push revoke verbs
- **Location**: crates/overlord/src/cli/merge.rs admin_revoke (l.1633-1669) and push_revoke (l.1744-1789); also admin_request (l.1597-1629) vs push_request (l.1708-1741)
- **Evidence**: Both revoke handlers carry the same ~20-line block: `if k.caller.claimed_session().is_none() { ("the user", given) } else { let caller = require_session(.., &Gate{ does, instead: "the main session, the user, or the session the yes was given to" }, ..)?; if caller == main_name(&k.db(), &k.key)? { (caller, given) } else if given.as_deref().is_none_or(|s| s == caller) { (caller.clone(), Some(caller)) } else { return Err(refused("{caller} drops only its own ... yes: only the main session or the user ends another session's")) } }`, differing only in the words `--admin` vs `push`. The two request handlers likewise repeat Keyed::of + require_session + grants::request + Notice{tag,subject,from,body} + tell_main + json shape, differing in tag/subject/body text.
- **Verification**: The revoker block is duplicated verbatim in admin_revoke (cli/merge.rs:1633-1669) and push_revoke (cli/merge.rs:1744-1789): the user/main-session/own-session branching and the refusal text differ only by the words '--admin' yes vs push yes. The two copies are currently identical in behaviour, so this is a maintenance risk on an authorization rule, not a live bug. The request handlers (admin_request l.1597, push_request l.1708) share only the Gate/require_session/Notice skeleton, so they are weaker duplication. cli/merge.rs is not off-limits. A helper taking the `what` word and building Gate.does and the refusal text from it keeps the texts identical.
- **Impact**: This is an authorization rule (which session may end another session's grant). A change to it (e.g. letting the orchestrator revoke, or tightening the user branch) must be made twice in step; a missed copy makes admin and push grants follow different revocation rules.
- **Refactor direction**: Extract `fn revoker(k: &Keyed, given: Option<String>, what: &str) -> Result<(String, Option<String>), Error>` returning (by, session) and call it from admin_revoke and push_revoke; optionally a shared `tell_main_of_request(notify, k, tag, subject, caller, body)` for the two request verbs. Keep the refusal texts identical via the `what` word.
- **Severity & priority**: Medium · priority 55 · confidence 0.9
- **Status**: fixed

### `r4-design-daemon-1` — Duplicated logic (DRY) with drift: config/daemon.rs write_private is still a second hand-written atomic write next to crate::atomic_file::write (r3-design-daemon-1 remainder; file now free)

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: config/daemon.rs write_private is still a second hand-written atomic write next to crate::atomic_file::write (r3-design-daemon-1 remainder; file now free)
- **Location**: crates/overlord/src/config/daemon.rs:277-305 write_private (+ Mode0600 trait l.265-273); crates/overlord/src/atomic_file.rs:27-49 write/write_temp
- **Evidence**: write_private builds its own temp name `{path}.{pid}.{n}.tmp` from a private static NEXT AtomicU64, opens create_new with mode 0600, write_all, sync_all, chmod 0600, rename, remove temp on error. atomic_file::write does the same with its own SEQ counter and `.<name>.<pid>.<n>.tmp` naming, optional mode, remove-on-error, but no fsync. write_private has 7 production callers (api/setup.rs:196, mimic/config.rs:146, node/channel.rs:100, node/identity.rs:182, vigie/config.rs:200,207, config/daemon.rs:251). Drift: two temp naming schemes, two counters, only one path fsyncs; a private Mode0600 extension trait exists only to set 0600 here.
- **Verification**: config/daemon.rs:277-305 write_private hand-rolls temp naming (own NEXT counter), create_new 0600, write_all, sync_all, chmod, rename, cleanup, while atomic_file.rs:27-49 does the same without fsync and with `.name.pid.n.tmp` naming; a third copy exists at node/approval.rs:695. Callers at api/setup.rs:196, mimic/config.rs:146, node/channel.rs:100, node/identity.rs:182, vigie/config.rs:200,207, daemon.rs:251 confirmed. Fix is feasible behaviour-preservingly by adding a synced variant to atomic_file (temp name is not observable output); not a BUG.
- **Impact**: The crate's stated 'one whole-file write' (atomic_file.rs module doc) has two implementations whose durability rules differ (sync_all only in write_private); a policy change must be made twice and new callers pick either.
- **Refactor direction**: Give atomic_file::write an optional sync flag (or a write_synced variant) and create_dir_all where callers need it, then make write_private a thin call `create_dir_all(parent); atomic_file::write(path, bytes, Some(0o600) /*synced*/)` mapping io::Error into Error; delete the NEXT counter and the Mode0600 trait.
- **Severity & priority**: Medium · priority 55 · confidence 0.9
- **Status**: fixed

### `r4-design-node-1` — Duplicated logic (DRY): three hand-written pending-request tables plus two copies of the send-then-await-with-timeout exchange

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): three hand-written pending-request tables plus two copies of the send-then-await-with-timeout exchange
- **Location**: crates/overlord/src/node/node_exec.rs Execs (l.242-291: waiting/wait/forget/forget_node/answered); crates/overlord/src/vault/mod.rs CentralVault waiting/wait/forget/forget_node + answered's waiter half (l.71, 89-114, 160-190); crates/overlord/src/node/mesh_relay.rs Waiting<H> (l.35-77); crates/overlord/src/node/link.rs Links::exec (l.654-689) and Links::vault_call (l.701-754)
- **Evidence**: Each table is a Mutex<Map<String,(NodeId|H, oneshot::Sender<Answer>)>> with the same wait (insert tx, return rx), forget (remove), forget_node (retain of != node) and answered (None -> 'no X waits for it (answered already, or past its time)', Some((of,_)) if of != node -> 'sent to another node', else remove+send). mesh_relay::Waiting<H> is already generic over the host but only typed to IrcResultBody. In link.rs, exec and vault_call both do new_frame_id -> table.wait -> self.call(Body) -> tokio::select!{answer, clock.sleep(within)} -> table.forget on error, with the 'revoked before it answered' message written twice.
- **Verification**: Execs (node/node_exec.rs:241-293), CentralVault's waiting table (vault/mod.rs:71,89-114,160-190) and mesh_relay::Waiting (node/mesh_relay.rs:35-77) implement the same wait/forget/forget_node/answered protocol, with only the error wording changed. Links::exec and Links::vault_call (node/link.rs:654-689, 701-754) both repeat new_frame_id -> wait -> call -> select{answer, sleep} -> forget. The stated drift does not change outcomes: a revoked node's entries are already removed by forget_node. A generic Waiting<H,A> with the per-kind messages as parameters keeps behaviour.
- **Impact**: A fix to the waiter protocol (e.g. the node-mismatch check, or the forget-on-timeout rule) must be made in three tables and two exchanges; the copies already drift (exec forgets only on timeout/refusal inside the select, vault_call forgets on any error after it).
- **Refactor direction**: Make mesh_relay::Waiting generic over the answer type (Waiting<H, A>) in a shared node module and hold one instance in Execs, CentralVault and the mesh relay; extract a Links::request<A>(node, table, body, within, what) helper used by exec and vault_call. Keep the per-kind error wording as a parameter.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: declined: the shared waiter table and capture/stop module need a parameterised stop policy (shutdown tails and output caps differ); risk of changing process shutdown

### `r4-design-orch-1` — Duplicated logic (DRY): the admin-merge and protected-push grant modules still repeat the same table code after ladder.rs

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): the admin-merge and protected-push grant modules still repeat the same table code after ladder.rs
- **Location**: crates/overlord/src/merge/admin_grants.rs read_grants (L89-109), grant (L149-219), revoke (L269-317), ticket_line (L404-); crates/overlord/src/merge/push_grants.rs read_grants (L92-112), grant (L163-213), revoke (L245-283), ticket_line (L371-)
- **Evidence**: ladder.rs now holds the shared level logic (stance, yes_holds, covering, allowed, holding, expiry). What is left is copied line for line. read_grants is the same 7-column SELECT and the same row mapping, with only the table and scope column changed (admin_merge_grant/pr vs protected_push_grant/branch). grant is the same validate, then refuse by stance, then build the struct with LADDER.expiry, then an atomic UPSERT with ON CONFLICT DO UPDATE on the same 5 columns, then event() and ticket_line(). revoke is the same read, filter by session, atomic delete+event+ticket_line, then u32::try_from(len).unwrap_or(u32::MAX). Each event()/ticket_line pair writes a 'granted'/'requested'/'revoked' line. Round 1 reported this as design-orch-3 (deferred: sec-api-trust). Both files are free now.
- **Verification**: read_grants is the same 7-column SELECT and row mapping in admin_grants.rs:89-109 and push_grants.rs:92-112. grant repeats the same upsert with ON CONFLICT DO UPDATE on the same columns (admin_grants.rs:184-210, push_grants.rs:189-209). revoke repeats the same filter, atomic delete, event, ticket_line and u32::try_from(len).unwrap_or(u32::MAX) (admin_grants.rs:266-314, push_grants.rs:245-283). The copies have already drifted in small ways: the admin side deletes inline and builds its event from Did, the push side calls delete_grant and builds its event from Where. A generic table helper is feasible if it keeps the SQL and the order of events.
- **Impact**: Each change to the grant lifecycle (a new column, a new event kind, the revoke count, the transaction boundary) has to be made twice by hand, and the two copies have already drifted (see the request finding).
- **Refactor direction**: Move the grant row (repo, scope, session, level, granted_by, granted_ts, expires_ts) and its read/upsert/delete/revoke loop into ladder.rs (or a merge/grant_table.rs). Make it generic over a small scope descriptor: table name, scope column, scope value as a SQL param. Keep only the scope check (positive/named_branch), the texts and covers() in each module.
- **Severity & priority**: Medium · priority 55 · confidence 0.9
- **Status**: fixed

### `r4-design-rustlib-2` — Duplicated logic (DRY): the 25 wire frame tags spelled in five parallel hand-written lists

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): the 25 wire frame tags spelled in five parallel hand-written lists
- **Location**: crates/overlord-node-proto/src/lib.rs: enum Body (l.133-~194), enum FrameType (l.199-225), FrameType::ALL (l.228-254), FrameType::as_str (l.257-285), Body::frame_type (l.290-~318), schemas() match (l.992-1018)
- **Evidence**: Each of the 25 frame kinds (Hello … Error) appears in Body, FrameType, ALL, as_str and frame_type, plus a sixth match in schemas() pairing it with its body type. as_str re-spells what #[serde(rename_all = "snake_case")] already produces (tests.rs:89-101 exists only to assert they agree). ALL is a fixed-size array `[FrameType; 25]`: a new variant left out of it still compiles, and then schemas() emits no schema file for it and the fixture test (which iterates ALL) never checks it.
- **Verification**: crates/overlord-node-proto/src/lib.rs writes the same 25 tags out in Body (l.133), FrameType (l.199-225), ALL (l.228-254, a fixed [FrameType; 25]), as_str (l.257-285), frame_type (l.290-318) and the schemas() match (l.992-1018). A 26th variant left out of ALL still compiles, so schemas() would silently skip its schema file, and tests.rs:89 iterates ALL, so it would not notice either. A macro_rules! table that keeps the variant order produces the same wire format and the same schema files.
- **Impact**: Adding one frame type means 6 coordinated edits in one file; forgetting ALL silently drops the new frame's committed JSON schema and its fixture check.
- **Refactor direction**: Generate Body, FrameType, ALL, as_str, frame_type and the schemas() table from one macro_rules! list of (Variant, BodyType, "tag") triples, or derive the tag string from serde (serde_json::to_value(t)) and the list from a single const; behaviour and wire format unchanged.
- **Severity & priority**: Medium · priority 55 · confidence 0.9
- **Status**: fixed

### `r4-state-daemon-3` — Second temp-file counter / atomic writer beside the crate's one

- **Category**: State management
- **Pattern**: Second temp-file counter / atomic writer beside the crate's one
- **Location**: crates/overlord/src/config/daemon.rs: write_private (l.280-310, static NEXT l.281) vs crates/overlord/src/atomic_file.rs: write / temp_beside (static SEQ l.11)
- **Evidence**: atomic_file.rs's module doc calls itself 'The crate's one whole-file write' with its own `static SEQ: AtomicU64`; config/daemon.rs keeps a second `static NEXT: AtomicU64` and re-implements temp file + 0600 mode + write_all + rename + cleanup (plus `sync_all` and `create_new`, which atomic_file lacks).
- **Verification**: config/daemon.rs:280-310 write_private has its own static NEXT counter, create_new, 0600 mode, write_all, sync_all, rename and cleanup. atomic_file.rs:10-48 calls itself 'the crate's one whole-file write', has its own SEQ and does no fsync. That is duplicated logic in two places with different durability policies. Adding a sync/create_new option to atomic_file::write keeps behaviour; the only visible change would be the temp file's name pattern (hidden '.name.pid.n.tmp' vs 'path.pid.n.tmp').
- **Impact**: Two global sequence counters and two durability policies for the same operation: daemon.json is fsynced, models.yml / session files / brief are not; a fix to one writer (e.g. adding fsync) misses the other.
- **Refactor direction**: Fold the sync and create_new behaviour into `atomic_file::write` (or an option on it) and make `write_private` a call to it with `Some(0o600)` after `create_dir_all`; delete `NEXT`.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `r4-state-orch-1` — Blocking OS file lock taken inside async verbs (shared lock state held across awaits on a tokio worker)

- **Category**: State management
- **Pattern**: Blocking OS file lock taken inside async verbs (shared lock state held across awaits on a tokio worker)
- **Location**: crates/overlord/src/swarm/rebrief.rs rebrief / rebrief_after / rebrief_after_write (lines 548-591)
- **Evidence**: All three async fns call std `File::lock()` (blocking flock) on rebrief_lock(key) then await rebrief_held (which awaits notices/pane deliveries) while holding it. rebrief_after_write is called from the async API handler api/routes/prompts.rs:201, rebrief from cli/lifecycle.rs:188, cli/prompt.rs:93, swarm/restart.rs:156, upgrade/advise.rs:171. The daemon pass (swarm/rules_pass.rs:72) uses try_lock, but two concurrent API prompt writes on the same workspace make the second block a tokio worker thread for the whole duration of the first rebrief. The open/lock/drop sequence is also copied three times.
- **Verification**: crates/overlord/src/swarm/rebrief.rs:549-550, 563-564 and 582-583 each call the blocking std File::lock() and hold the flock across rebrief_held().await; the open/lock/drop sequence is copied three times. The API route api/routes/prompts.rs:201 runs this in the daemon, so a second concurrent prompt write on the same workspace parks a worker thread in flock. The runtime is multi-thread (cli/mod.rs:678), so this is degradation, not a deadlock. One helper that acquires the lock via spawn_blocking and then runs the body keeps the same ordering and outputs.
- **Impact**: A second concurrent rebrief on one workspace parks a runtime worker in a syscall rather than yielding; under a few concurrent prompt edits the daemon's runtime threads stall. Three copies of the lock protocol must be kept in step.
- **Refactor direction**: Extract one `async fn with_rebrief_lock<T>(s, key, f)` that acquires the flock via tokio::task::spawn_blocking (or a try_lock + clock sleep loop as claim_store in rpc/hosting.rs does) and runs the body; make the three entry points call it.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `r4-arch-api-7` — Leaky abstraction: guard facts query sessions, subjects and merge_slot tables with raw SQL outside their store modules

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: guard facts query sessions, subjects and merge_slot tables with raw SQL outside their store modules
- **Location**: crates/overlord/src/guard/facts.rs: l.172-178 (SELECT name FROM sessions WHERE workspace=? AND main=1), known_repos l.206-215, owner_of l.222-240, pr_owner l.249-262 (state IN ('preparing','ready','called','expired'))
- **Evidence**: guard/facts.rs (newly free) reads four tables directly: the main-session query duplicates store::sessions::recorded_main_name (store/sessions.rs:463); owner_of re-derives a ticket's session that merge::slots::ticket_session_of already answers (used by cli/merge.rs:64); pr_owner hard-codes the live slot states as a SQL string list, a second copy of SlotState::is_open (cli/merge.rs:99 uses s.state.is_open()). Round 3 fixed the same pattern in session_host.rs (r3-arch-api-6).
- **Verification**: guard/facts.rs:172-178 repeats the exact query of store::sessions::recorded_main_name (store/sessions.rs:463-472), and pr_owner (facts.rs:249-262) hard-codes ('preparing','ready','called','expired'), a string copy of SlotState::LIVE_ATTACHED_SQL (merge/slots/rows.rs:42). owner_of's id branch (facts.rs:229-238) queries subjects directly; its slug branch already calls ticket_session_of. For a behaviour-preserving fix, use LIVE_ATTACHED_SQL, not is_open as the direction suggests, because is_open also includes 'ordered' (rows.rs:73-88) and would change who the guard sees as owner.
- **Impact**: The slot state machine and the sessions schema each have a second, string-level definition in the guard; adding a slot state or changing how the main session is recorded silently changes who the merge guard thinks owns a PR or is main, with no compile error.
- **Refactor direction**: Call store::sessions::recorded_main_name and merge::slots::ticket_session_of; add a merge::slots `live_slot_session_of_pr(db, key, repo, pr)` built on SlotState::is_open (or its SQL constant) and use it in pr_owner; keep known_repos in store (store::workspaces/tickets) beside open_worktrees_everywhere.
- **Severity & priority**: Medium · priority 50 · confidence 0.8
- **Status**: partly fixed: known_repos and owner_of's id branch keep their SQL (no store function exists yet; the store modules belong to other packages)

### `r4-arch-node-3` — Leaky abstraction / circular dependency (ticket waits owned in two modules)

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction / circular dependency (ticket waits owned in two modules)
- **Location**: crates/overlord/src/node/offline.rs: open_tickets (l.157-166), wait_on_node / wait_one_on_node (l.172-247), hold_node_waits (l.250-279), drop_waits (l.282-312); crates/overlord/src/swarm/waits.rs: declare_wait_here (l.~212-300)
- **Evidence**: node/offline.rs issues raw SQL against the swarm's `waits` and `subjects` tables (DELETE FROM waits ..., SELECT EXISTS ... released_ts/woken_ts, UPDATE waits SET held_ts..., INSERT INTO waits ...) and appends ticket history itself, re-implementing the declare/replace semantics swarm::waits::declare_wait_here already has (same INSERT INTO waits + wait_declared_entry history append). Meanwhile swarm/waits.rs imports crate::node::offline::WAIT_KIND and crate::node::registry::is_live_name: node -> swarm tables and swarm -> node, a cycle.
- **Verification**: node/offline.rs:157-312 issues raw SQL on waits/subjects (DELETE l.202/217/287, UPDATE l.222/273, INSERT INTO waits l.230), duplicating the INSERT and history append of swarm/waits.rs declare_wait_here (l.283,290), while swarm/waits.rs:137-140,241-243,660 imports node::offline::WAIT_KIND and node::registry::is_live_name — a two-way dependency with wait-set rules owned in two places. Moving the SQL into swarm::waits helpers called by offline.rs keeps behaviour if statement order inside the transaction is preserved.
- **Impact**: A change to the wait set's schema or its released/woken/told rules must be made in both swarm/waits.rs and node/offline.rs; the node module silently depends on invariants of the swarm's waits pass (e.g. 'a set released but not told is left for the waits pass') that it cannot see.
- **Refactor direction**: Give swarm::waits the operations node needs (add_fact_if_parked, hold_facts(kind, pred), drop_session_waits(session, reason)) and the WAIT_KIND constant for node facts; node/offline.rs calls them with its parked check and node names. swarm keeps the only SQL on waits; node keeps the decision of when.
- **Severity & priority**: Medium · priority 50 · confidence 0.8
- **Status**: declined: transaction ordering risk

### `r4-arch-rustlib-3` — Leaky abstraction: a checker documented as pure still writes through its Probe by default, and its doc states a narrower scope than it has (re-report of r3-arch-rustlib-1, deferred to guard-secret-scan-base; guard/mod.rs now free)

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: a checker documented as pure still writes through its Probe by default, and its doc states a narrower scope than it has (re-report of r3-arch-rustlib-1, deferred to guard-secret-scan-base; guard/mod.rs now free)
- **Location**: crates/overlord-core/src/guard/mod.rs: module doc l.1-5; Probe::record_protected_push l.262-267, Probe::vault_scan l.283-288; check_bash l.453-462 (Spend::Record); classify_bash l.466-476; record_spent/record_protected_pushes l.557-575
- **Evidence**: The module doc says 'The merge guard's checker ... Pure: every fact about the host ... comes through Probe'. Yet the Probe trait has a write, record_protected_push, whose doc says it puts the push on the ticket's history and event log and 'spends an ask-every-time yes'. The public entry point check_bash calls traced_bash with Spend::Record, so every caller spends by default (overlord/src/guard/node_exec.rs:58, guard/session.rs:220). Only the pub(crate) classify_bash opts out, and only builds.rs:162 uses it. The doc's scope ('whether a command line ... would merge, push to a protected branch, or touch another session's merge slot') also leaves out the rules the module now dispatches to: vault, http, tools, code, channels, writes, launchers (guard/rules/*.rs).
- **Verification**: The doc at crates/overlord-core/src/guard/mod.rs:1-5 calls the checker "Pure" and limits its scope to merge, push and merge-slot rules. Yet check_bash (l.453-462) passes Spend::Record, so bash_verdict calls record_spent (l.519-521), which calls probe.record_protected_push (l.557-575). That probe write spends an ask-every-time yes and logs the push (l.262-267). check_code (l.540) also records unconditionally. Only the pub(crate) classify_bash opts out. This is a hidden side effect on the main public API, the trap round 2 hit in builds, not a live bug today. To fix it without changing behaviour, return the pushes to record from the check and have the callers (guard/session.rs, node_exec.rs) record them before running the command, or at minimum correct the doc.
- **Impact**: A new caller reading the doc will treat check_bash as a side-effect-free query and spend a user's push authorisation, which is the failure round 2 found in builds::launches. The side effect is reachable through the only public API, and it is hidden.
- **Refactor direction**: Split decision from effect: have check_bash return the verdict plus the pushes it would record (e.g. a Vec<(repo, branch)> in an Authorised value) and let the host caller (guard/session.rs, node_exec.rs) call record_protected_push. Remove the write from Probe, which then becomes read-only and matches its 'Pure' doc. Update the module doc to the guard's current rule families.
- **Severity & priority**: Medium · priority 50 · confidence 0.8
- **Status**: partly fixed: the decision/effect split is not done

### `r4-clarity-node-2` — Inconsistent convention: crate's one mutex helper bypassed

- **Category**: Code clarity
- **Pattern**: Inconsistent convention: crate's one mutex helper bypassed
- **Location**: crates/overlord/src/node/** (link.rs 8 sites, placed.rs 3, offline.rs 3, move.rs 3, node_exec.rs 4, approval.rs 2, follow.rs, session.rs, uplink.rs, tail.rs, mirror.rs, node_vault.rs, node_vault/fake.rs), vault/mod.rs 2, vault/run.rs 2, browser/http.rs, github_app/daemon.rs, upgrade/advise.rs; private copies: node/mesh_relay.rs:31 fn lock, github_app/mod.rs:369 fn lock, mimic/node_keys.rs:21 fn lock, upgrade/advise.rs:100 fn lock
- **Evidence**: crates/overlord/src/locks.rs:1 '//! The crate's one way to take a std mutex.' defines `pub fn lock`. rg finds 0 uses of `locks::lock` in the node slice, ~60 inline `.lock().unwrap_or_else(PoisonError::into_inner)` in non-test node-slice code, and 4 private re-definitions of the same helper.
- **Verification**: locks.rs:1-8 declares the crate's one mutex helper, yet node/** uses inline `.lock().unwrap_or_else(PoisonError::into_inner)` (e.g. link.rs:320,458,485; placed.rs:139-167; move.rs:434,886,978; vault/mod.rs:90,94) and private copies exist at node/mesh_relay.rs:31, github_app/mod.rs:369, mimic/node_keys.rs:21, upgrade/advise.rs:100. Identical semantics, so a mechanical replacement is behaviour-preserving; upgrade/run.rs:49 (off-limits) must be left alone.
- **Impact**: Two spellings of one concept; the poison policy documented in one place is re-stated ~60 times, and each private `lock` hides whether it is the crate's policy or a local variant.
- **Refactor direction**: Replace inline calls and the four private `fn lock` with `crate::locks::lock(&mutex)`; drop the PoisonError imports.
- **Severity & priority**: Medium · priority 50 · confidence 0.9
- **Status**: fixed

### `r4-complex-api-1` — Long multi-concern function with repeated best-effort notify blocks

- **Category**: Appropriate complexity
- **Pattern**: Long multi-concern function with repeated best-effort notify blocks
- **Location**: crates/overlord/src/cli/merge.rs: update (l.474-~612, ~140 lines)
- **Evidence**: One async fn validates flags (ci-override, head, edits), resolves the full head via GitHub, runs the CI gate, writes the slot, notifies orchestrator and main session for a CI override, fetches head facts, asks for a review and dispatches it. ~23 branch points, 4 nested `if let`/match levels in the head-changed block, 5 separate `if let Err(e) = ... { tracing::info!(...) }` swallow blocks. train_add (l.1220-1320, ~100 lines) repeats the same shape (read-head, refresh, register, tell_worker, tell_train, two logged-and-ignored notifications).
- **Verification**: `update` at crates/overlord/src/cli/merge.rs:474-616 runs flag validation, head completion, the ci_gate and mass_deletion gates, slots::refresh, the CI-override notices and the review ask in one body. It has five log-and-ignore blocks (l.557, 569, 594, 607, 611), so its branch count exceeds 15. Splitting it into stages and adding a best_effort helper preserves the order of effects and the log text. train_add (l.1220) has the same shape.
- **Impact**: Reading or changing one stage (e.g. the review ask) means holding the whole verb in mind; stages cannot be tested apart from Ctx/DB/GitHub.
- **Refactor direction**: Split into private stages: parse_update_args -> validate_and_edit(db) -> record(slot) -> notify_ci_override -> ask_review_for_new_head; add a `best_effort(label, result)` helper replacing the repeated log-and-ignore blocks. Same split for train_add (resolve_carried_head / register / notify).
- **Severity & priority**: Medium · priority 50 · confidence 0.85
- **Status**: partly fixed: update and train_add are not split into stages (their effects interleave db writes and awaits; the split was not worth the risk this round)

### `r4-complex-node-3` — Constructor with 11 parameters (data clump, lint suppressed)

- **Category**: Appropriate complexity
- **Pattern**: Constructor with 11 parameters (data clump, lint suppressed)
- **Location**: crates/overlord/src/node/session.rs:168 NodeSessions::new
- **Evidence**: 11 params (backend, home, central, uplink, clock, exec, snapshots, sessions_root, prompt, local, env) carrying #[allow(clippy::too_many_arguments)]; sibling constructors HostProbe::new (7), NodeApprovals::new (7) take overlapping subsets (backend, uplink, exec, clock, prompt, env); node/run.rs main builds them.
- **Verification**: NodeSessions::new (crates/overlord/src/node/session.rs:168-180) takes 11 params, three of them PathBuf (home, snapshots, sessions_root) that a caller could swap silently, and carries allow(clippy::too_many_arguments) at 164-167. It is called from run.rs:261 and from 6 test sites (approval/tests.rs:440,986,1171; approval/tests/prompt.rs:378; follow/tests.rs:274; run/tests.rs:96; session/tests.rs:112), and its body re-passes overlapping deps to NodeApprovals::new (182-189). A deps or paths struct is behaviour-preserving.
- **Impact**: Every call site (5+ in tests plus run.rs) lists 11 positional args of mostly Arc<dyn _>; adding a dependency touches all; swapped same-typed PathBuf args (home, snapshots, sessions_root) compile silently.
- **Refactor direction**: Introduce a NodeSessionsDeps/NodePorts struct (backend, uplink, clock, exec) shared by NodeSessions, NodeApprovals and NodeExecs, and a paths struct {home, snapshots, sessions_root}.
- **Severity & priority**: Medium · priority 50 · confidence 0.85
- **Status**: fixed

### `r4-design-daemon-3` — Duplicated logic (DRY): stored-minutes-as-seconds conversion inlined five times beside an existing helper

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): stored-minutes-as-seconds conversion inlined five times beside an existing helper
- **Location**: crates/overlord/src/supervisor/tickets.rs:697-727 tickets (stuck, ci_red, idle_nudge, nudge_window, main_wait_remind); crates/overlord/src/supervisor/stagnation.rs:73-79 minutes_setting; crates/overlord/src/store/stored.rs:36 stored_seconds
- **Evidence**: tickets() repeats `stored_int(db, key, X_SETTING, X_MINUTES)? as f64 * 60.0` five times, each under its own identical 4-line #[allow(clippy::as_conversions, clippy::cast_precision_loss, reason = ...)] block (25 lines of attribute boilerplate). The same module tree already has stagnation.rs minutes_setting (stored_int(..).max(1) as f64 * 60.0), and store/stored.rs provides stored_seconds for the seconds case but no minutes counterpart. Similar per-module unit converters: pins.rs:63 days, watcher/store.rs:572 days, reviewer/held.rs:124 minutes.
- **Verification**: supervisor/tickets.rs:697-727 repeats `stored_int(..)? as f64 * 60.0` five times each under an identical 4-line #[allow] block, with .max(1) only on ci_red; stagnation.rs:73-79 minutes_setting is the same with .max(1); store/stored.rs:30-37 has stored_seconds but no minutes counterpart. A stored_minutes helper with explicit .max(1) at clamping sites preserves values exactly.
- **Impact**: Each new minutes setting copies the cast and its lint waiver; whether a zero is clamped (.max(1) in ci_red and minutes_setting, not in stuck/idle_nudge) is decided per copy and easy to get wrong.
- **Refactor direction**: Add `stored_minutes(db, key, id, fallback) -> Result<f64, Error>` (seconds) to store/stored.rs beside stored_seconds, carrying the single lint waiver; call it from tickets.rs (applying .max(1) explicitly where the site clamps today) and make stagnation.rs minutes_setting use it.
- **Severity & priority**: Medium · priority 50 · confidence 0.9
- **Status**: fixed

### `r4-design-node-2` — Duplicated logic (DRY): bounded-output capture and process-group shutdown written twice

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): bounded-output capture and process-group shutdown written twice
- **Location**: crates/overlord/src/node/node_exec.rs KILL_GRACE/DRAIN_GRACE (l.194-196), Captured/capture/drained (l.295-340), signal_group (l.343-350), timeout->SIGTERM->grace->SIGKILL->drain in run (l.755-780); crates/overlord/src/vault/run.rs OUTPUT_MAX_BYTES/KILL_GRACE/DRAIN_GRACE (l.30-38), Captured/capture/drained (l.89-125), signal_group (l.256-263), the same shutdown sequence (l.405-422)
- **Evidence**: Both files declare identical constants (KILL_GRACE = 2 s, DRAIN_GRACE = 500 ms, a 1 MiB output cap), an identical Captured{bytes,truncated} struct, the same 64 KiB-chunk capture loop that keeps the first N bytes and sets truncated, the same drained() that aborts the reader after DRAIN_GRACE and lossily decodes, and the same signal_group that ignores ESRCH; only the tracing prefix differs. The run tail (wait with timeout, TERM the group, wait KILL_GRACE, KILL, drain both pipes, KILL the group again) is copied too.
- **Verification**: Captured, capture, drained and signal_group are near-identical in node/node_exec.rs:295-350 and vault/run.rs:89-125,256-263, and both files declare KILL_GRACE=2 s and DRAIN_GRACE=500 ms (node_exec.rs:194-196, run.rs:35-38). The evidence overstates two points. The node's cap is EXEC_OUTPUT_MAX_BYTES=256 KiB (overlord-node-proto lib.rs:622), not 1 MiB. The shutdown tails also differ: vault/run.rs:405-422 sends TERM and a final KILL on every run, while node_exec.rs:755-780 does so only after a timeout. A shared helper must take the cap, log label and stop policy as parameters to stay behaviour-preserving.
- **Impact**: Any change to how a command's output is bounded or how its group is stopped (e.g. the grace, the cap, a leftover-child fix) must be made twice, on the node's exec and the central's with_credentials, and they can silently diverge.
- **Refactor direction**: Move Captured, capture, drained, signal_group and the grace constants into one shared module (e.g. crate::processes::captured) parameterised by the byte cap and a log label; have both runners call one stop_and_drain helper.
- **Severity & priority**: Medium · priority 50 · confidence 0.85
- **Status**: declined: the shared waiter table and capture/stop module need a parameterised stop policy (shutdown tails and output caps differ); risk of changing process shutdown

### `r4-arch-node-1` — God Object

- **Category**: Architecture coherence
- **Pattern**: God Object
- **Location**: crates/overlord/src/node/link.rs: struct Links (l.~189-212) and Links::take (l.1123-1446)
- **Evidence**: Links has 20 fields covering 8 subsystems (nodes/conns, placed: PlacedSessions, mirrors: TranscriptMirrors, approvals: Approvals, execs: Execs, vault: CentralVault, moves/transfers, upgrade_failures, mesh_relay) and 26 pub fns (rg -c 'pub (async )?fn' link.rs). Links::take is a ~320-line frame dispatcher: after frame dedup/replay checks it matches ~20 Body variants and reaches into self.vault (loaded/answered), self.upgrade_failures, self.placed, self.mirrors/ask_tails, self.approvals, self.execs, self.mesh_relay and self.release. vault/mod.rs:73 even documents CentralVault as 'held as vault in Links'.
- **Verification**: Links (node/link.rs:206-246) holds connection state plus placed, mirrors, approvals, execs, vault, moves/transfers, upgrade_failures and mesh_relay; take (link.rs:1123-~1446) is a ~320-line dispatcher reaching into execs (l.1354), mesh_relay (l.1228,1387,1396) and others. Two concerns (transport/seq bookkeeping vs. feature routing) mixed in one type. Extracting a router called once per new frame is feasible behaviour-preserving if lock order and call order are kept.
- **Impact**: Every new node frame type or central-side node feature (vault, exec, mesh, approvals, upgrade) edits link.rs, the file that also owns the security-critical handshake and seq bookkeeping; the transport and the feature routing change for unrelated reasons and cannot be tested apart.
- **Refactor direction**: Keep Links to connections, handshake and seq/ack bookkeeping (Taken, RecentIds, send_on, serve, check). Move the post-dedup Body match into a separate router (e.g. node/central_router.rs) that owns the feature handles (PlacedSessions, TranscriptMirrors, Approvals, Execs, CentralVault, mesh relay, upgrade failures) and receives (node, link facts, body); Links calls it once per new frame. Behaviour and lock order (nodes then db) unchanged.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: declined: splitting Links::take/serve/check (frame dispatch under the nodes lock, handshake security code) is a multi-hour behaviour-sensitive refactor; names were improved (r4-clarity-node-3)

### `r4-arch-orch-2` — Duplicated GitHub client: land.rs carries its own gh pr view / compare / commits / update-branch / merge calls beside merge/gh.rs, the module documented as what a slot reads off GitHub

- **Category**: Architecture coherence
- **Pattern**: Duplicated GitHub client: land.rs carries its own gh pr view / compare / commits / update-branch / merge calls beside merge/gh.rs, the module documented as what a slot reads off GitHub
- **Location**: crates/overlord/src/merge/land.rs read_view:110-133 (LAND_FIELDS:107), behind_by:136-151, parents:154-172, update_branch:193-210, merge_pr:217-257; vs merge/gh.rs read_pr_with:137-174 (PR_FIELDS), compare_status:268-288
- **Evidence**: gh.rs's module doc: 'What a merge slot reads off GitHub through `gh`: a pull request's state, base and head, the checks on its head...'. land.rs nonetheless builds its own `gh pr view --json` with a second field list (LAND_FIELDS vs PR_FIELDS, overlapping state/headRefOid/baseRefName/headRefName/statusCheckRollup/title/body) and its own `gh api repos/{repo}/compare/{a}...{b}` call (behind_by, `.behind_by`) next to gh.rs's compare_status (same path, `.status`), each with its own copy of the `exec.run(call_with(..)); if read.code != 0 { Error::internal(format!("gh api {path}: {}", js_trim(&read.err))) }` error mapping.
- **Verification**: land.rs read_view:110-133 runs its own `gh pr view --json LAND_FIELDS` (107) with the same error/malformed-reply mapping as gh.rs read_pr_with:137-152, and behind_by:136-151 calls `repos/{repo}/compare/{base}...{head}` beside gh.rs compare_status:268. GitHub access for merges is split across two modules with copied error mapping. A pure move into gh.rs keeps the calls and error text; neither file is held.
- **Impact**: GitHub access for merges lives in two modules; a change to how gh is invoked or its errors are reported (auth env, retry, rate-limit handling, the batched reader in gh_batch.rs) must be made in both, and readers looking for 'what overlord asks GitHub' miss half of it.
- **Refactor direction**: Move read_view/LandView, behind_by, parents, update_branch and merge_pr into merge/gh.rs (or a merge/gh/ submodule) beside read_pr_with and compare_status, sharing one gh-api error helper; land.rs imports them. Pure move, same calls.
- **Severity & priority**: Medium · priority 45 · confidence 0.8
- **Status**: fixed

### `r4-arch-rustlib-1` — God module: core::state mixes five unrelated concerns and knows every subsystem's secret files (re-report of round-1 arch-rustlib-3, deferred then; state.rs now free)

- **Category**: Architecture coherence
- **Pattern**: God module: core::state mixes five unrelated concerns and knows every subsystem's secret files (re-report of round-1 arch-rustlib-3, deferred then; state.rs now free)
- **Location**: crates/overlord-core/src/state.rs: subsystem file constants l.82-127 (SECRET_FILES l.111); StateDir l.129-230 (session_host_store, api_token_file, mimic_key_file, vigie_token_file, vigie_webhook_key_file, browser_key_file, web_enroll_token_file, node_identity_file, central_key_file, node_snapshots_dir, node_transcripts_dir, node_approval_runs_dir, panel_dir); time helpers timestamp/hhmm/iso/iso_millis/parse_ts/date_utc/days_from_civil/TZ l.226-375; LogSink thread-local l.250-270; api_port l.377; open_lock_file l.386
- **Evidence**: The module doc (l.1) itself lists 'the state dir, the test guard, the log sink, lock files and time helpers'. Time formatting is not about the state dir, and core already has a clock module (clock.rs) for time. LogSink/set_log_sink/log_sink are used only by the overlord binary (cli/mod.rs:55,647,673,680; telemetry/subscriber.rs:109,141; telemetry/otel.rs:396); no core or db code uses them. api_port is an overlordd listener setting (daemon/mod.rs:265, upgrade/run.rs:507). StateDir has a getter per subsystem (Mimic, Vigie, browser, node, panel), so a new subsystem secret means editing core: a constant, a getter and SECRET_FILES.
- **Verification**: The module doc at crates/overlord-core/src/state.rs:1 lists five concerns. The file holds the StateDir secret-file getters for Mimic, Vigie, browser, node and panel (l.157-225), the time helpers timestamp/hhmm/iso/iso_millis/parse_ts (l.233-305), a thread-local LogSink (l.255-270) used only by overlord's cli/mod.rs:55,673 and telemetry/subscriber.rs:17 and otel.rs:35, and API_PORT/api_port. This is a module that mixes unrelated concerns, so Medium holds; it is not a bug. Moving the items and re-exporting them at their old paths preserves behaviour. Keep `overlord_core::state::api_port` importable for upgrade/run.rs:20, which is off-limits.
- **Impact**: The shared core crate changes for unrelated reasons (a new daemon secret, a log routing change, a timestamp format). A reader looking for time parsing or log routing has to find it in 'state'. The daemon-only log sink couples core to the binary's telemetry design.
- **Refactor direction**: Behaviour-preserving split: move timestamp/hhmm/iso/iso_millis/parse_ts and their helpers into a core `time` module beside clock.rs, re-exported at the old paths only long enough to migrate the callers; move LogSink/set_log_sink/log_sink into overlord::telemetry (their only consumer); move api_port next to the daemon's listener config; keep state.rs for StateDir, refuse_live/live_state_dir and the secret-file table.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: partly fixed: api_port stays in state (held upgrade/run.rs imports it), open_lock_file and the secret-file getters stay (the direction keeps StateDir and its files there); callers not migrated (re-exports kept, ~70 importers in other packages)

### `r4-complex-daemon-1` — God function: startup sequence of ~200 lines, 6 spawned tasks, nested async block

- **Category**: Appropriate complexity
- **Pattern**: God function: startup sequence of ~200 lines, 6 spawned tasks, nested async block
- **Location**: crates/overlord/src/daemon/mod.rs: serve (lines 507-709)
- **Evidence**: 203-line fn with 6 params; inside one `async { }` block (ran) it runs ~25 sequential phases: leftover bind cleanup, skill-source migration, hooks, hosting load, runtime build, cron scheduler+reconcile, startup, 6 tokio::spawn/spawn_blocking (mimic boot, mesh relay, voice carry, omp readiness loop, doctor pin warnings, marketplace migrate), a duplicated `if env.get("OVERLORD_UNDER_TEST").is_none()` guard twice, API listen/router, legacy-role retirement with a 3-level nested match (match -> match -> guard arm, 3 near-identical tracing::info arms), then the stop select! with three branches and shutdown. Cleanup ordering spans the async block and the code after it.
- **Verification**: serve spans crates/overlord/src/daemon/mod.rs:507-709 with many inline boot phases, several tokio::spawn/spawn_blocking tasks (564,570,576,605,620,629), the same OVERLORD_UNDER_TEST guard twice (618,627) and two identical 'legacy sessions not retired' log arms in a nested match (657-676). Extracting helpers called in the same order preserves log/event order; it is not a bug, just a long mixed-concern function.
- **Impact**: Boot ordering invariants are only documented by comments inside one function; any new boot step must be threaded through it. Not unit-testable in pieces; the legacy retirement and omp-readiness loop cannot be exercised without the whole serve.
- **Refactor direction**: Extract behaviour-preserving helpers in daemon/: `spawn_background_boot(&env,&clock,&open_db,&hosting,&rt)` (mimic, mesh relay, voice, build cache), `spawn_host_probes(&env)` (the two UNDER_TEST-gated blocking tasks sharing one guard), `omp_readiness_loop`, `retire_legacy_homes(&rt,&hosting)` (flattening the nested match with a single `log_retired(Result<..>)`), and `await_stop(signal,&hosting)`. serve keeps only the ordering.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed

### `r4-complex-node-2` — Long function mixing handshake phases

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing handshake phases
- **Location**: crates/overlord/src/node/link.rs:848-996 Links::serve and :1001-1120 Links::check
- **Evidence**: serve 148 lines (~23 branches): semaphore, random bytes, ephemeral gen, offer, timed receive, sealed vs legacy handshake, key agreement error framing, accept, then the frame loop. check 119 lines (~17 branches) verifies sealed and unsealed answers and builds refusals inline.
- **Verification**: Links::serve is at crates/overlord/src/node/link.rs:848-996 and check at 1001-1120; both are long and interleave the sealed and legacy handshake branches with refusal construction (e.g. refusal text ~1114-1118). Splitting them into phase functions that keep the same error text and send order is feasible; it is security-sensitive code, so the refactor needs care.
- **Impact**: Sealed and legacy handshake paths are interleaved, so each security-relevant branch can only be reviewed inside a 150-line body.
- **Refactor direction**: Split serve into offer(), await_answer(), establish(sealed|legacy) and the frame loop; split check into check_sealed/check_legacy sharing a refuse helper.
- **Severity & priority**: Medium · priority 45 · confidence 0.8
- **Status**: declined: splitting Links::take/serve/check (frame dispatch under the nodes lock, handshake security code) is a multi-hour behaviour-sensitive refactor; names were improved (r4-clarity-node-3)

### `r4-complex-orch-1` — Long function mixing abstraction levels

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing abstraction levels
- **Location**: crates/overlord/src/merge/attach.rs:293-456 attach_pr
- **Evidence**: 164-line async fn: ~25 decision points (`?`-guarded awaits, 6 `if`/`if let`, 4 nested blocks, two `lock(db)` scoped blocks, `match` with guards inside `format!`). Mixes GitHub reads (merge_auth/read_now/read_repo_now), ownership check via spawn_blocking, Conventional Commit refusal, head-facts read, 6 DB writes (slots::attach, attach_link, reassign_reviewer, train::attach_in, register_in, ask_review) in one lock scope, message composition, and 3 notifications.
- **Verification**: merge/attach.rs:293-456 attach_pr does run ~164 lines mixing GitHub reads (merge_auth/read_now/read_repo_now ~:311-313), the spawn_blocking ownership check (~:324-338), the Conventional Commit refusal (:343-350), ensure_head_facts (:353-368), one locked block of DB writes (:369-410) and notice composition plus three best-effort sends. Extracting check/record/notice helpers keeps the same call sequence, error text and log order, so it is behaviour-preserving. Not a bug.
- **Impact**: Cannot test the refusal rules, the persistence step or the notice text apart; every change to attach touches one 160-line body.
- **Refactor direction**: Extract `check_attachable` (state/ownership/squash subject), `record_attach` (the locked DB block returning slot+carried), `attach_notice` (body text) and `tell_attached` (the three best-effort sends); attach_pr keeps the sequence.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed

### `r4-complex-web-1` — Long function / god component

- **Category**: Appropriate complexity
- **Pattern**: Long function / god component
- **Location**: web/src/features/chat/Composer.tsx Composer (lines 106-503)
- **Evidence**: One memo component body of ~398 lines with ~49 branch points (if/?:/&&/||/??). It wires ~20 hooks (useComposerDraft, useAttachments, useBuiltins, useCatalog, useChipEditor, useChipHint, useComposerTools, useSend with 16 fields, useComposerRoute, useCompletions, useGhost, useSuggestionAnchor, useSavedDraft, ...), holds 5 useId values, a cite-focus effect, the completion `choose` handler, and inline drag/drop and pointer-down focus handlers plus a textarea with a computed aria-describedby list inside ~270 lines of JSX.
- **Verification**: Composer (web/src/features/chat/Composer.tsx:106-503) is one ~398-line memo body that wires many hooks, a citation-focus effect and ~270 lines of JSX, so complexity is well above 15. Composer.tsx is not off-limits. Extracting the prompt row into a child component and the focus effect into a hook can keep rendered output and event order the same.
- **Impact**: The biggest function in web/src: any change to the input, chips, suggestions or routing means reading the whole 400-line body, and none of its sub-areas can be tested without rendering the full composer.
- **Refactor direction**: Keep Composer as the wiring root, and move the prompt row (sigil, Suggestions/RefCards/ChipTip layer, textarea with its aria wiring and key handling) into its own component, like the existing CitedList/ImageChips/ComposerDialogs, taking `chips`, `hinting`, the completions result and `ghost` as props. Move the citation-focus effect into a small `useFocusOnNewCitation(cited, input)` hook. Behaviour stays the same.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: partly fixed: citation-focus effect extracted to `useFocusOnNewCitation`; the prompt-row component is left (about 25 props to thread through a new child, risk not worth a low-value split). Covered by Composer.test.tsx.

### `r4-complex-web-3` — Long function mixing abstraction levels

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing abstraction levels
- **Location**: web/src/features/browser/BrowserLiveView.tsx BrowserScreen (lines 128-369)
- **Evidence**: 242 lines, ~36 branch points. One component owns the WebSocket lifecycle and message dispatch (frame/state/gone effect), a native wheel-listener effect, focus-on-hold, mouse forwarding (`onMouse` with a 3-way if/else-if/else whose pressed and released branches build the same mouseFrame with only the event kind differing), drag-off release (`onLeave`), key and paste forwarding, and the JSX.
- **Verification**: BrowserScreen (BrowserLiveView.tsx:153-369) holds the WebSocket lifecycle effect, a native wheel effect, focus-on-hold and the key, mouse and paste handlers alongside the JSX. In onMouse, the mousePressed and mouseReleased branches (lines 233-256) build an identical mouseFrame and differ only in focus and in pressed.current. Merging those branches and extracting hooks keeps the frames sent and their order.
- **Impact**: The transport, the input translation and the view sit together, so the input-forwarding rules (pressed-button tracking, paste shortcut, held gating) can only be tested by rendering the screen against a socket.
- **Refactor direction**: Extract `useBrowserLiveSocket(id)` returning {link, tab, frame, send, page} and `useRemoteInput({held, send, picture, page, surface})` returning the event handlers. Merge the pressed and released branches of onMouse into one mouseFrame call that takes `event: kind`. Behaviour stays the same.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: partly fixed: `useBrowserLiveSocket(id)` extracted; mousePressed/mouseReleased branches merged into one `mouseFrame` call (same frames and order). The `useRemoteInput` hook is left. The browser test file cannot import in this tree (generated packages/api client lacks getApiBrowser, a sibling's work), so BrowserLiveView is verified by tsc only.

### `r4-design-daemon-2` — Duplicated logic (DRY) with drift: 'clip text to N with a closing …' written ~8 times, half counting chars and half UTF-16 units

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: 'clip text to N with a closing …' written ~8 times, half counting chars and half UTF-16 units
- **Location**: crates/overlord/src/prompts/unreadable_pin.rs:29-34 clip; crates/overlord/src/supervisor/push.rs:49-57 cut; crates/overlord/src/supervisor/stagnation.rs:301-308 short; crates/overlord/src/memory/recall.rs:343-350 excerpt; crates/overlord/src/session_files/transcript.rs:334-339 and 364-371 cut_result; crates/overlord/src/pins.rs:546-555 fit_title; crates/overlord/src/titles.rs:134-146; crates/overlord/src/sweeper/broadcast.rs:95-102 clip_words
- **Evidence**: Each site re-implements 'if length <= max return text else take max-1 and push …'. Units drift: unreadable_pin.rs, transcript.rs and pins.rs count UTF-16 units via slice_utf16; push.rs, stagnation.rs, recall.rs and titles.rs count chars(). Bounds drift: recall.rs excerpt takes 160 chars then appends … (161 total) while the others take max-1 (exactly max). push.rs and recall.rs also collapse whitespace first with the identical `split_whitespace().collect::<Vec<_>>().join(" ")`.
- **Verification**: Verified copies: unreadable_pin.rs:29-34 (UTF-16), pins.rs:546-555 (UTF-16, max-1), push.rs:49-57 and stagnation.rs:301-308 (chars, max-1), recall.rs:343-350 (chars, takes 160 then appends …, 161 total); push.rs and recall.rs share the split_whitespace join. A shared helper per unit is feasible keeping each site's current unit and bound (recall excerpt as max+1 wrapper), so outputs need not change; unifying units would be a behaviour change and is out of scope.
- **Impact**: Every new display limit re-decides chars vs UTF-16 and max vs max-1; texts headed for the TS panel (which measures UTF-16) are cut differently depending on which copy produced them.
- **Refactor direction**: Add one helper next to overlord_core::json::slice_utf16, e.g. `clip_utf16(text, max) -> String` (max-1 units + …) plus a `one_line(text)` whitespace collapser; replace the plain copies (unreadable_pin clip, stagnation short, push cut, recall excerpt, transcript l.337) with it, keeping word-aware titles.rs/broadcast.rs and the length-suffixed cut_result as wrappers over it. Changing chars→UTF-16 at the chars sites is a behaviour change for non-BMP text and must be decided per site.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: partly fixed: the copies in memory/recall.rs, session_files/transcript.rs, titles.rs and sweeper/broadcast.rs belong to other packages

### `r4-design-orch-4` — Single responsibility: merge/land.rs combines a GitHub REST client, a pure step decision, the renumber protocol and the async land driver

- **Category**: Design principle adherence
- **Pattern**: Single responsibility: merge/land.rs combines a GitHub REST client, a pure step decision, the renumber protocol and the async land driver
- **Location**: crates/overlord/src/merge/land.rs: GitHub calls read_view/behind_by/parents/update_branch/merge_pr (L110-258); decide/LandFacts/SendBack (L259-433); renumber_asked_on/renumber_push_allowed/renumbered_head/branch_head/adopt_renumber/renumber_body/ask_renumber (L533-756); land_slot/land/update/merge/send_back/blocked/refused (L767-1200)
- **Evidence**: A 1480-line file with four groups that do not depend on each other's internals. The renumber group (about 225 lines) writes and reads merge_event RENUMBER_ASKED rows with its own SQL, and the guard calls it (renumber_push_allowed is the guard's renumber_push probe). Its subject is the sequenced-path collision that merge/sequenced.rs already owns. The GitHub wrappers take &dyn Exec and know nothing about slots.
- **Verification**: merge/land.rs (about 1480 lines with its tests) holds four separable groups: GitHub wrappers over &dyn Exec (L110-258), decide and LandFacts (L259-433), the renumber group (L533-756), and the async driver (L767-1200). The guard reaches into the land driver for renumber_push_allowed (guard/facts.rs:191), and the tests import RENUMBER_ASKED from land (tests/passes/sequenced.rs:6). merge/gh.rs and merge/sequenced.rs already exist as homes for this code. Moving the code without changing it is behaviour-preserving, but the guard, the tests and the use paths must be updated.
- **Impact**: Changes to the guard's renumber permission, to GitHub API plumbing, or to land sequencing all land in the same large file. Readers have to page past unrelated code, and the guard-facing probe is buried in the land driver.
- **Refactor direction**: Move the renumber group to merge/sequenced.rs (or merge/renumber.rs) beside Collision, and the GitHub wrappers to merge/gh.rs, which already exists. Keep decide and the async driver in land.rs. Moving code only; no behaviour change.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed

### `r4-state-web-1` — Two parallel models for browser-kept settings (module store vs per-component snapshot), plus raw access

- **Category**: State management
- **Pattern**: Two parallel models for browser-kept settings (module store vs per-component snapshot), plus raw access
- **Location**: web/src/lib/storage.ts useHeldPerKey/useStoredList/useStoredSizes/usePersistedFlag (lines 55-131); web/src/lib/storedSetting.ts storedSetting; web/src/features/chat/navigator/NavigatorToggle.tsx lastMode/LAST_KEY (lines 8-31)
- **Evidence**: storedSetting (used by cats/store.ts, reading/reading.ts, theme/colourTheme.ts, lib/keys.ts) is a module-level store read through useSyncExternalStore, so every reader of a key updates together and can follow other tabs. useHeldPerKey instead reads localStorage once into one component's useState and writes back with writeStored, with no listeners and no storage-event handling; it backs usePersistedFlag('chat.details'), useStoredSizes(RAIL_WIDTH_KEY / SUMMARY_SPLIT_KEY / workspace.table.*.widths) and useStoredList(workspace.table.*.folded / column visibility). NavigatorToggle uses a third way: readStored(LAST_KEY) during render and writeStored on toggle, outside both models.
- **Verification**: Confirmed: useHeldPerKey (web/src/lib/storage.ts:59-70) copies the stored value into one component's useState with no listener, while storedSetting (web/src/lib/storedSetting.ts:11-48) is a shared store that can follow other tabs; NavigatorToggle.tsx:11-14,29 uses raw readStored/writeStored, a third convention. Each key read through the storage.ts hooks has one reader today (sidebar.tsx:154, SummarySplit.tsx:55, columnWidths.ts:28, state.ts:49, useDataTable.tsx:296, details.ts:5), so the stale-copy problem is latent, not a current bug; medium is kept because the same concept is implemented in two places. A behaviour-preserving unification is feasible if it does not enable followOtherTabs for keys that do not follow other tabs today and keeps persist:false as local state; storage.test.ts covers the hooks.
- **Impact**: A persisted choice behaves differently depending on which helper holds it: a second component reading the same key through the useHeldPerKey hooks keeps a stale copy until remount, and those keys never follow another tab while storedSetting keys can. A contributor adding a setting must pick between three conventions, and moving a key from one to another changes its sync behaviour silently.
- **Refactor direction**: Build useStoredList/useStoredSizes/usePersistedFlag on storedSetting (one store per key, created lazily in a keyed Map), keeping the persist:false page-only override as local state layered on top; route NavigatorToggle's last-navigator key through the same store. Behaviour for today's single readers is unchanged.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: declined: behaviour change

### `r4-arch-node-2` — God Object / misleading boundary name

- **Category**: Architecture coherence
- **Pattern**: God Object / misleading boundary name
- **Location**: crates/overlord/src/node/session.rs: struct NodeSessions (l.125-158), NodeSessions::handle (l.281-384)
- **Evidence**: NodeSessions is named for sessions but is the node daemon's whole frame router: its fields hold transfers, tails, approvals: NodeApprovals, execs: NodeExecs, vault: OnceLock<NodeVault>, follow: OnceLock<Follow> (self-upgrade), mesh_relay: OnceLock<NodeMeshRelay>; setters set_vault/set_follow/set_mesh_relay inject them after construction; the module doc (l.1-34) lists 10 frame families (spawn, send, stop, session, op, ask_approval, approve/deny, exec, vault, peers/irc, tail) handled in handle().
- **Verification**: NodeSessions (node/session.rs:125-158) carries vault/follow/mesh_relay as OnceLocks set via set_vault/set_follow/set_mesh_relay (l.215-230), and handle (l.281-384) routes Spawn, Send, Stop, Op, AskApproval, Exec, Vault, Session, Tail, Upgrade, Approve, Deny, Peers/Irc. The name hides a whole-node router and late injection makes dependencies implicit. A router built with all handles in run.rs is a behaviour-preserving split.
- **Impact**: A node feature unrelated to sessions (vault, upgrade, mesh, exec) must be wired into session.rs, and readers looking for where the node routes a vault or upgrade frame do not look in 'session'. The late-set OnceLocks make the dispatch's dependencies implicit (a missing set_* is only a runtime refusal).
- **Refactor direction**: Split the node's frame routing out of NodeSessions: a NodeRouter (node/router.rs) built once in run.rs with all its handles (sessions, approvals, execs, vault, follow, mesh relay, tails, transfers) as constructor arguments, dispatching Body variants; NodeSessions keeps spawn/send/stop/report/poll/op/snapshot. Mirrors the central-side split of Links.
- **Severity & priority**: Medium · priority 42 · confidence 0.85
- **Status**: partly fixed

### `r4-arch-daemon-1` — Inconsistent ownership of settings: three conventions, and config depends back on feature modules (re-report of round-1 arch-daemon-3; config/{stored,settings,daemon}.rs are now free)

- **Category**: Architecture coherence
- **Pattern**: Inconsistent ownership of settings: three conventions, and config depends back on feature modules (re-report of round-1 arch-daemon-3; config/{stored,settings,daemon}.rs are now free)
- **Location**: crates/overlord/src/config/stored.rs:94-198 (SWEEPER_*, FOOTPRINT_MODEL, WATCHERS_*, TITLES_*, MEMORY_*, supervisor STALL_*, reviewers.*, ADMIN_MERGE, PROTECTED_PUSH); config/daemon.rs:84-179 (MCP_CHECK_EVERY, UPGRADE_*, QUEUE_WAIT, SECRET_COOLDOWN, INBOX_KEEP, BACKUP_KEEP, CAPABILITY_TTL, HIBERNATE_AFTER); config/settings.rs:152-181,254-272,315-337,394,500-529; footprint/config.rs:8
- **Evidence**: Setting ids live in three places by no rule: config/stored.rs holds ~50 feature-specific ids and defaults (sweeper.*, watchers.*, navigator.*, memory.*, supervisor.stall.*, merge.admin, guard.push); config/daemon.rs holds another ~25 (upgrade.*, processes.*, secrets.*, vigie.inbox-keep-days, backup.keep, lavish.capability-ttl-seconds, rpc.hibernate-after-minutes); while merge/facts.rs:31-38, merge/policy.rs:14-23, merge/gh.rs:88, ci_main/pass.rs:40, github_broker.rs:14, browser/mod.rs:29-32, mimic/config, vigie/config, watch429/settings, plugins/dev own theirs. config/settings.rs then reaches back into those features (crate::merge::policy::AUTO_MERGE l.315, merge::facts::ASYNC_* l.334-337, ci_main::pass::REPO_SETTING l.333, vigie::config::* l.268-272, mimic::config::* l.254-257, watch429::settings l.152, session_access/browser setting ids per profile l.164-181) and dispatches StaticRow::{MimicKey,VigieToken,VigieWebhookKey} to feature writers (l.527-529). config/*.rs references crate::merge 29x, vigie 24x, session_access 20x, browser 19x, mimic 12x, plugins 11x; vigie, merge, mimic, plugins and browser import crate::config back (cycles). footprint/config.rs:8 still re-exports `pub use crate::config::stored::{FOOTPRINT_DEFAULT, FOOTPRINT_MODEL}`.
- **Verification**: config/stored.rs:109-120 defines feature ids such as SWEEPER_*, FOOTPRINT_MODEL and WATCHERS_*, and config/daemon.rs:136-152 defines UPGRADE_* and QUEUE_WAIT. Other features keep their own ids, and config/settings.rs reaches back into them: crate::watch429 at 152-153, browser at 166-181, mimic and vigie at 254-272, merge::policy/gh/facts and ci_main::pass at 315-337, and the StaticRow writers at 500-529. No single rule says where a setting goes, so adding one means editing several modules, and config and the feature modules depend on each other. A spec-registry refactor that keeps the same ids, defaults and order preserves behaviour and touches no off-limits file, but it is wide, so ease is moderate.
- **Impact**: Adding a setting has no single rule for where its id/default go; each feature's settings are split across its module, config/stored.rs or config/daemon.rs, plus a listing in config/settings.rs and sometimes a StaticRow variant and match arm, so config grows and recompiles with every feature and the config<->feature cycles prevent testing either alone.
- **Refactor direction**: Pick one convention: each feature exports its spec list (id, default, check, section, optional writer) and config/settings.rs collects them through one registry slice; move WATCHERS_*/SWEEPER_*/TITLES_*/FOOTPRINT_*/MEMORY_*/STALL_* and the feature rows of config/daemon.rs next to their features (or the reverse, all ids in config), drop the footprint re-export, and replace the per-feature StaticRow variants with a writer fn carried in the spec. Behaviour unchanged (same ids, defaults, order).
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: partly fixed: the config→cron registry inversion is gone and the row order is a declarative table; moving ~75 setting ids to their features is not done

### `r4-arch-web-1` — Circular dependencies between the dock feature and the features whose bodies it hosts

- **Category**: Architecture coherence
- **Pattern**: Circular dependencies between the dock feature and the features whose bodies it hosts
- **Location**: web/src/features/dock/Dock.tsx:28-32 (imports BriefTab, BrowserLiveView, PluginFrame, SessionPromptTab, TerminalView); web/src/features/dock/tabs/{ArtifactsTab,FilesTab,NotificationsTab}.tsx:1-2; web/src/features/dock/DockTabs.tsx:36 (plugins/screenIcons)
- **Evidence**: Import-graph count over web/src/features (non-test): dock imports artifacts, brief, browser, files, notify, plugins(2), prompts, terminal, and every one of them imports dock back: artifacts->dock 4 (ArtifactPanel, opener), brief->dock 3 (Brief, Note, Pinned), browser->dock (BrowserLiveView), files->dock 3 (FilePanel), notify->dock 2 (Bell, NotifyShell), plugins->dock (PluginFrame), prompts->dock 2 (SessionPromptTab), terminal->dock (useOpenTerminal). Further consumers outside the cycle: chat (ChatHead, ComposerMenus, SessionChat), sessions (TaskMenu, TicketPanel), inbox (InboxPage, TodoPanel), table/panelParts.tsx:8, routes/_authed/browser.tsx:7. DockProvider (462 lines) is both the dock's state context and the API ~20 features call (useDock, useDockOrNull, useDockPromptsOrNull, useDockTerminalsOrNull, useDockBrowsersOrNull, useDockLayoutOrNull, useCiteSink, useFocusRequest), so the state layer and the body-hosting layer sit in one directory and import each other.
- **Verification**: The cycle is real. Dock.tsx:28-32 and tabs/{ArtifactsTab,FilesTab,NotificationsTab}.tsx import feature bodies, and those features import dock/DockProvider back (brief/Brief.tsx:12, prompts/SessionPromptTab.tsx:11, browser/BrowserLiveView.tsx:40, artifacts/opener.ts:3). The proposed fix needs DockProvider.tsx moved into a lower layer, and that file is off-limits (held by an open PR). A registry on the Dock.tsx side alone would leave every hosted feature still depending on DockProvider. Not a behaviour bug.
- **Impact**: Each hosted feature can only be loaded, tested or changed together with the dock, and the dock cannot be tested without pulling brief, browser, plugins, prompts and terminal. Adding a tab kind means editing Dock.tsx BodyOf plus tabs/builtin.tsx plus DockTabs. The cycle crosses feature boundaries (a state/context module depending upward on UI features that depend on it).
- **Refactor direction**: Split the dock by direction of dependency: move the state/context API (DockProvider hooks, DockRow, DockFullScreen, ItemSlot) into a low layer (e.g. web/src/lib/dock or components/dock) that imports no feature; leave Dock.tsx/ShellDock as the single composition point (in shell) that maps tab kinds to feature bodies, or let each feature register its tab body in a registry the dock reads. Features then import only the low layer. Note DockProvider, ArtifactPanel, PluginFrame and Note are held by PR #175, so do the Dock.tsx/tabs side first and the DockProvider move after that PR lands.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-clarity-daemon-5` — Long function with nested async block

- **Category**: Code clarity
- **Pattern**: Long function with nested async block
- **Location**: crates/overlord/src/daemon/mod.rs:507-709 serve()
- **Evidence**: 202-line async fn: migration, hooks, event bus, Hosting::load, then a nested `let ran: Result<(), Error> = async { ... }.await` that builds the runtime, cron scheduler, startup schedules, job tables, listener, relaunch, loops, terminals, mesh relay, lavish shutdown; teardown order is spread across the inner block and the outer tail.
- **Verification**: daemon/mod.rs:507-709 serve() is about 200 lines. Its nested `let ran: Result<(), Error> = async { ... }.await` at :540 holds the runtime, the scheduler, the job tables, binding, relaunch, the loops and part of the teardown. The rest of the teardown is in the outer tail (hosting.close, the 'overlordd: stopped' log), so cleanup order is split across two levels. Extracting named steps while keeping statement, log and teardown order identical is feasible, though care is needed with the values they borrow and move.
- **Impact**: The start/stop sequence (the daemon's most order-sensitive code) can only be understood by reading 200 lines top to bottom; the inner-block/outer-tail split of cleanup is easy to break.
- **Refactor direction**: Extract named steps (prepare_store, start_scheduler, bind_and_relaunch, run_until_stopped, shut_down) keeping the same order, so serve() reads as the sequence its doc comment already lists.
- **Severity & priority**: Medium · priority 40 · confidence 0.8
- **Status**: fixed

### `r4-complex-orch-3` — Long function with nested match, loop and closure

- **Category**: Appropriate complexity
- **Pattern**: Long function with nested match, loop and closure
- **Location**: crates/overlord/src/merge/pass.rs:112-226 tell
- **Evidence**: 114 lines; one match with 5 arms, each building multi-part format! strings; Closed arm nests `for` → `if let` → `if let` (depth 5) and an `orchestrator` closure capturing 4 values; 5 params; ~20 decision points.
- **Verification**: merge/pass.rs:112-222 tell is ~110 lines: the orchestrator closure captures s/notify/t/named (:116-124), and the match on Settled has 5 acting arms plus a no-op arm (:125-221). The Closed arm nests for → let/if let → if let Err (:158-176). One function per arm with pure text builders keeps the recipients, the text and the warn order. Not a bug.
- **Impact**: Wording of each settle notice is only reachable through a Swarm and notify sink; arms differ in recipients, so a new Settled variant forces editing a 114-line body.
- **Refactor direction**: One function per Settled arm (`tell_merged`, `tell_closed` incl. `tell_dissolved_carried`, `tell_expired`, `tell_head_moved`) with the notice text as pure fns returning String.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: fixed

### `r4-complex-rustlib-5` — High parameter count and data clump threaded through a wrapper chain

- **Category**: Appropriate complexity
- **Pattern**: High parameter count and data clump threaded through a wrapper chain
- **Location**: crates/overlord-core/src/guard/mod.rs:453-528 check_bash, classify_bash, traced_bash, bash_verdict
- **Evidence**: check_bash has 6 params (command, cwd, probe, session, who, trace); classify_bash identical 6; traced_bash 7 (adds spend); bash_verdict 7 (command, cwd, probe, session, who, seen, spend). The same six-tuple is forwarded through four functions that differ only by `Spend`.
- **Verification**: Verified: crates/overlord-core/src/guard/mod.rs:453-528 has check_bash (6 params), classify_bash (6), traced_bash (7 with spend) and bash_verdict (7 with seen and spend); check_bash and classify_bash differ only in the Spend variant. Not a bug. The private traced_bash/bash_verdict chain can take a shared BashRun value with check_bash and classify_bash kept as the public signatures, since check_bash is called from builds.rs, node_exec.rs, session.rs and several test files; changing the public signature would reach those callers.
- **Impact**: Every new input to the bash check edits four signatures plus callers; check_bash/classify_bash are pure wrappers differing in one enum value.
- **Refactor direction**: Introduce a `BashRun<'a>{command,cwd,probe,who}` (or `BashCall`) value and pass `(&BashRun, &mut Defs, trace, Spend)`; keep check_bash/classify_bash as one-line entry points.
- **Severity & priority**: Medium · priority 40 · confidence 0.9
- **Status**: fixed

### `r4-design-rustlib-3` — SRP violation: module mixing unrelated concerns (re-report of design-rustlib-2; state.rs no longer off-limits)

- **Category**: Design principle adherence
- **Pattern**: SRP violation: module mixing unrelated concerns (re-report of design-rustlib-2; state.rs no longer off-limits)
- **Location**: crates/overlord-core/src/state.rs (whole module: constants l.21-111, StateDir l.129-226, time helpers workspace_tz/timestamp/hhmm/iso/iso_millis/parse_ts/date_utc/days_from_civil l.228-375, log sink thread_local l.255-271, api_port l.377, open_lock_file l.386)
- **Evidence**: The module doc (l.1) itself lists five concerns: 'The state dir, the test guard, the log sink, lock files and time helpers'. They share no state: time helpers are imported from state:: by 53 non-test files, StateDir by 54, the log sink by 3, open_lock_file by 6. A per-subsystem file-name registry (13 SECRET_FILES, GitHub app, vigie, mimic, browser, node keys) also lives here.
- **Verification**: The module doc at crates/overlord-core/src/state.rs:1 itself names five concerns. The file holds StateDir (l.129), the secret-file constants (l.75-111), time helpers (timestamp l.233, hhmm l.241, iso l.273, iso_millis l.282, parse_ts l.304), the log-sink thread_local (l.257-271), api_port (l.377) and open_lock_file (l.386), and these share no state. Moving the time and log-sink helpers into their own modules is a pure move plus import updates, but it touches many importing files.
- **Impact**: Five independent reasons to change one 615-line module; a time-formatting change and a secret-file addition collide in the same file, and readers looking for date parsing must know to search `state`.
- **Refactor direction**: Move the time helpers into a `time` module (re-export from state for one release is not needed: migrate the 53 imports), the log sink into its own `log_sink` module, and open_lock_file next to physical_path/atomic file helpers; keep StateDir and its file names in state.rs.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: partly fixed: same as arch-rustlib-1 (time + log sink moved; imports not migrated, re-exported)

### `r4-complex-orch-4` — Long function, sequential validate+write+patch

- **Category**: Appropriate complexity
- **Pattern**: Long function, sequential validate+write+patch
- **Location**: crates/overlord/src/swarm/part_edit.rs:744-854 promote_rules
- **Evidence**: 111 lines, ~18 decision points: 4 refusal guards, rule-existence loop with nested `any`, 2 matches on promote.block for doc build, insert_part, save_layer, a loop with `match v.origin` calling patch_rule, a block-emptying `if let` with another match, third save_layer, roles loop. Block header/footer selection is matched 3 separate times.
- **Verification**: swarm/part_edit.rs:744-854 promote_rules is ~111 lines. It runs 4 refusal guards, a rule-existence loop (:763-767), the doc build with two block matches plus the block_text closure (:769-788), insert_part, save_layer, an origin match loop calling patch_rule (:811-827), a block-emptying section with two more matches (:828-842), a second save_layer and a roles loop. RuledBlock is matched several times as claimed. Extracting the doc build and the source retirement keeps the write order. Not a bug.
- **Impact**: Partial-failure order (new part saved before source layer updated) is hard to reason about; each stage cannot be tested alone.
- **Refactor direction**: Extract `promotion_doc` (build PromptDoc), `retire_promoted_from_source` (origin loop + block emptying) and keep promote_rules as validate → insert → retire → include; fold the three block matches into one helper on RuledBlock.
- **Severity & priority**: Medium · priority 38 · confidence 0.85
- **Status**: fixed

### `r4-arch-orch-4` — Layer inversion / bidirectional dependency: store calls up into merge and watcher (re-report of r3-arch-orch-1; files now free)

- **Category**: Architecture coherence
- **Pattern**: Layer inversion / bidirectional dependency: store calls up into merge and watcher (re-report of r3-arch-orch-1; files now free)
- **Location**: crates/overlord/src/store/sessions.rs:22-23, 734, 749 (merge::train::rename_driver_in), 806 (merge::slots::rename_live_slots_session); store/workspaces.rs:12-13,161; store/tickets.rs:664, 677, 710 (merge::slots::move_live_slots), 740, 768-769, 839 (watcher::store::{pause,finalize,forget}); store/task_links.rs:446,457,624,677,738 (merge::slots SQL macros)
- **Evidence**: store modules import merge::slots::Slot / merge::train::Train and return Vec<(Train, Vec<Slot>)> (workspaces.rs:161, sessions.rs:734); tickets::assign calls merge::slots::move_live_slots twice and exposes MovedSlot; ticket close/unassign/remove call watcher::store; task_links splices 5 SQL fragments owned by merge::slots. merge/slots and watcher in turn import store, so store is not a leaf. None of these files is in held4.tsv.
- **Verification**: store/sessions.rs:22-23,749,806 calls merge::train::rename_driver_in and merge::slots::rename_live_slots_session; store/tickets.rs:677,710 calls merge::slots::move_live_slots and 740,768-769,839 calls watcher::store; task_links.rs:446-677 splices merge::slots SQL macros. merge and watcher also import store, so the dependency is bidirectional and the cascades are hidden in persistence code. Lifting them to a swarm-level caller within one db.atomically keeps behaviour, though the change spans many callers; none of these files is held.
- **Impact**: The persistence layer cannot be read or changed without the merge state machine and the watcher; slot/train move semantics and slot SQL fragments are edited in store files, and the cascades (reassign moves slots, rename ends trains, close finalizes the watcher) are hidden from the swarm/merge callers that own those rules.
- **Refactor direction**: Keep store as row access for its own tables; move cascades one layer up (a swarm-level assign/close/rename running store row writes, merge::slots::move_live_slots and watcher::store::pause in one db.atomically); have init_workspace/write_main return the rename pair for the caller to end trains; give task_links a merge-owned view instead of SQL macros.
- **Severity & priority**: Medium · priority 35 · confidence 0.7
- **Status**: declined: wide cascade move

### `r4-complex-node-6` — Large dispatch and long functions with nested branches

- **Category**: Appropriate complexity
- **Pattern**: Large dispatch and long functions with nested branches
- **Location**: crates/overlord/src/node/session.rs:281-381 NodeSessions::handle; browser/mux.rs:552-668 Mux::response; node/node_vault.rs:584-682 grant
- **Evidence**: handle: 100 lines, ~24 branches, inline tokio::spawn bodies for Stop and Exec plus an inline Vault refusal builder; response: 116 lines, ~22 branches, nesting 5 (match -> if let Some(obj) -> match session_id -> ...); grant: 98 lines, ~20 branches, sign-in reuse vs password prompt vs from_item.
- **Verification**: NodeSessions::handle (crates/overlord/src/node/session.rs:281-381) is a flat dispatch with inline tokio::spawn bodies for Stop (288-299) and Exec (305-317) and an inline vault refusal builder (318-334). Mux::response (crates/overlord/src/browser/mux.rs:552-668) and grant (crates/overlord/src/node/node_vault.rs:584-682) are each about 100 lines with nested branches. The handle match is mostly simple routing, so its CC overstates the cost, but the mixing of routing with work is real. Moving the arms into methods is behaviour-preserving.
- **Impact**: Each mixes routing with the work of its arms; moderate CC (15-24).
- **Refactor direction**: Move inline arms (stop, exec, vault refusal) into methods; split Mux::response into rewrite_reply and filter step; split grant into reuse/sign_in/open.
- **Severity & priority**: Medium · priority 35 · confidence 0.7
- **Status**: partly fixed

### `r4-complex-rustlib-2` — Long function with ~58 branch points and a copy-pasted table in match arms

- **Category**: Appropriate complexity
- **Pattern**: Long function with ~58 branch points and a copy-pasted table in match arms
- **Location**: crates/overlord-core/src/guard/rules/programs.rs:873 extra_wrapper (L873-1013)
- **Evidence**: 141 logic lines, ~58 branch tokens; ~35 match arms, each `command(after_options(args, <value-flag list>, n))`; inline `&[...]` flag lists (runuser 9 flags, chrt 6, torsocks 8) sit beside named consts (PARALLEL_VALUES, NSENTER_VALUES...) so the same kind of data lives in two forms; bespoke arms (taskset, runuser, sg, mise|asdf, watchexec, direnv) carry real logic inside the same match. mise|asdf arm re-matches `name` inside its own arm.
- **Verification**: Verified: extra_wrapper spans crates/overlord-core/src/guard/rules/programs.rs:873-1013 with about 35 match arms. Inline value-flag slices are present beside named consts: runuser has 9 entries, chrt 6, torsocks 8. The mise|asdf arm re-matches `name` inside its own arm (`match name { "mise" => ..., _ => ... }`). Not a bug; the table-driven split can keep every outcome unchanged.
- **Impact**: Cyclomatic complexity >15 (about 40 arms/guards); adding a wrapper requires reading the whole function to know which style to use.
- **Refactor direction**: Move pure-table wrappers into a const `[(&str, &[&str] values, usize skip)]` looked up by name; keep only the wrappers with special handling (taskset, runuser, chrt, sg, mise/asdf, watchexec, direnv, nix-shell) as small named fns; split mise and asdf instead of re-matching name.
- **Severity & priority**: Medium · priority 35 · confidence 0.9
- **Status**: fixed

### `r4-complex-rustlib-4` — Long function / SQL-row mapping with three abstraction levels

- **Category**: Appropriate complexity
- **Pattern**: Long function / SQL-row mapping with three abstraction levels
- **Location**: crates/overlord-db/src/history.rs:83 create_and_backfill (L83-235)
- **Evidence**: 153 logic lines, ~36 branches; seven near-identical `entries.extend(placed(c, SQL, |r| {...}))` blocks, each embedding a SQL string, row decoding, and domain-entry construction (NewEntry::new with tier/kind/text literals), then a final insert loop; table creation also lives in the same function.
- **Verification**: Verified: create_and_backfill spans crates/overlord-db/src/history.rs:83-235 (~153 lines) and creates the table with execute_batch(TABLE). It contains six `entries.extend(placed(` blocks at lines 87, 132, 146, 178, 199 and 220, not the seven the finding states, each embedding SQL, row decoding and NewEntry construction. Not a bug; one private fn per source table preserves the insert order if the blocks are chained in the same sequence.
- **Impact**: Each source table's backfill cannot be tested or read on its own; function exceeds 100 lines with one block per table.
- **Refactor direction**: One private fn per source table (`backfill_subjects`, `backfill_notes`, `backfill_reviews`, ...) returning Vec<(ws,slug,NewEntry)>; create_and_backfill becomes create table + chain + insert loop.
- **Severity & priority**: Medium · priority 35 · confidence 0.85
- **Status**: declined: create_and_backfill is migration step 54's code (overlord-db history.rs), a frozen migration step this package must not edit.

### `r4-design-rustlib-1` — Interface segregation gap (re-report of r3-design-rustlib-2; guard/mod.rs now free)

- **Category**: Design principle adherence
- **Pattern**: Interface segregation gap (re-report of r3-design-rustlib-2; guard/mod.rs now free)
- **Location**: crates/overlord-core/src/guard/mod.rs::Probe (l.209-295); implementor crates/overlord/src/guard/node_exec.rs impl Probe for NodeExecProbe (l.123-~220)
- **Evidence**: Probe has 24 methods mixing git facts (branch, default_branch, config, config_all, url_rewrites, git_aliases, repo_root, repo_form, known_remote_paths), gh facts (gh_aliases), shell/file/env facts (shell_defs, read_file, file_kind, program_path, env, physical_path, state_dir), overlord ledger reads AND writes (owner, protected_push, record_protected_push, renumber_push, protected_branches), the vault scan and MCP tool mapping (vault_scan, overlord_tool). NodeExecProbe answers branch, default_branch, git_aliases, read_file, repo_root, physical_path, repo_form, known_remote_paths with Err(unreadable(..)) and config, config_all, url_rewrites, gh_aliases, shell_defs, env with empty values: 14 of its ~19 required methods are refusals or no-ops (>20% threshold). Seven methods carry default no-op bodies for the same reason.
- **Verification**: The Probe trait (crates/overlord-core/src/guard/mod.rs:209-295) mixes git, gh, shell and env reads with the push-ledger write record_protected_push and with vault_scan and overlord_tool. NodeExecProbe (crates/overlord/src/guard/node_exec.rs:123-226) answers most host facts with Err(unreadable) or empty values. The impact is overstated: program_path, file_kind, protected_branches, vault_scan and overlord_tool have default bodies, so a new fact with a default does not force an edit in every implementor. A supertrait split that keeps `&dyn Probe` preserves behaviour, but it touches about 15 implementors, most of them test doubles.
- **Impact**: Every new host fact forces an edit of all 11 Probe implementors (3 production: guard/host.rs, guard/node_exec.rs, rules/context.rs test host; 8 test doubles under node/**/tests.rs, rpc/remote/fake_node.rs); a write (record_protected_push) hides inside a read-facts interface.
- **Refactor direction**: Split Probe by client need: a GitFacts/HostFacts read trait, a PushLedger trait (protected_push, record_protected_push, renumber_push, protected_branches) and an Integrations trait (vault_scan, overlord_tool); Probe becomes a supertrait bundle so call sites keep `&dyn Probe`, and NodeExecProbe implements only what it can answer plus an explicit unreadable host-facts impl.
- **Severity & priority**: Medium · priority 35 · confidence 0.8
- **Status**: declined: a supertrait split of Probe touches ~15 implementors, most in crates/overlord (guard/node_exec.rs, session.rs, test doubles) owned by other packages; defaults already spare implementors, no behaviour issue.

### `r4-complex-orch-2` — High cyclomatic complexity, many early exits

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity, many early exits
- **Location**: crates/overlord/src/merge/pass.rs:398-488 SlotsPass::run_slot
- **Evidence**: 91 lines, 6 parameters (self, s, key, t, round, heads, now), ~18 decision points: 3 early `return Ok(())`, `if let ... &&` let-chains, two re-reads of the same slot row, read/CI-cover computation, settle, red notice, facts, check, land, review ask in one body; also mutates `heads` out-param.
- **Verification**: merge/pass.rs:398-488 run_slot is ~90 lines with ~15 decision points (early returns :411, :415, :440, :444, :447, :465; let-chains :462-466 and :467-478) and mutates the heads out-param (:449). The evidence overstates one point: there is one re-read (slot_of_no :439) plus adopt_landing_head (:446), not two re-reads of the same row. The stale-row guard (:443) is order-sensitive, so a split must keep the exact sequence; that is feasible. Not a bug.
- **Impact**: Round logic for one slot cannot be tested without a Swarm; the order-sensitive stale-row guard (updated_ts.to_bits) is buried mid-function.
- **Refactor direction**: Split into `read_slot_view` (repo_read, covered, ci_now, PrNow), `fresh_slot` (re-read + updated_ts guard + adopt_landing_head) and the post-settle `check_and_land`; return heads entry instead of the &mut map.
- **Severity & priority**: Medium · priority 32 · confidence 0.7
- **Status**: partly fixed: heads stays an out-param

### `r4-complex-rustlib-1` — Long function, ~150 lines of logic, one 15-arm destructuring match

- **Category**: Appropriate complexity
- **Pattern**: Long function, ~150 lines of logic, one 15-arm destructuring match
- **Location**: crates/overlord-core/src/guard/shell.rs:1185 Parser::param (L1185-1340)
- **Evidence**: ~154 logic lines, ~20 branch points. One match over 16+ ParameterExpr variants; the four default/assign/alternative/error arms repeat the same (parameter, indirect, test_type, value) tuple; a second `if indirect || indexed` stage and a (op,arg) stage follow, mixing 'classify variant' with 'build Segment' at two levels (early returns inside the match plus a fall-through tail).
- **Verification**: Verified: Parser::param spans crates/overlord-core/src/guard/shell.rs:1185 to about 1338 (~150 lines). The four colon-test arms (UseDefaultValues, AssignDefaultValues, UseAlternativeValue, IndicateErrorIfNullOrUnset) repeat the same (parameter, indirect, Some((colon(test, ..), value))) tuple, and the `indirect || indexed` early return and the (op, arg) tail sit beside the match. This is a structural refactor, not a behaviour bug; the split preserves outputs.
- **Impact**: Adding a bash parameter operator means editing a 150-line function with early-return and fall-through paths mixed; hard to unit-test arm by arm.
- **Refactor direction**: Split into `evaluated_operator(expr) -> Option<(param, indirect, op, value)>` for the four test-type variants and a `pattern_texts(expr) -> Option<(param, Vec<&str>)>` for the pattern/substring/replace variants; keep param() as dispatch + the final Segment build.
- **Severity & priority**: Medium · priority 30 · confidence 0.9
- **Status**: fixed

### `r4-complex-rustlib-3` — Long function mixing per-program operand tables with a nested closure and nested match

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing per-program operand tables with a nested closure and nested match
- **Location**: crates/overlord-core/src/guard/rules/programs.rs:150 written_operands (L150-267)
- **Evidence**: 118 logic lines, ~23 branch points; defines two closures (`operands`, `long_or_short`) then a match whose `cp|install|rsync|ln` arm contains a nested match building per-program 20-entry value-flag lists inline (rsync 20, install 9) plus a `[&[...][..], values].concat()` allocation.
- **Verification**: Verified: written_operands spans crates/overlord-core/src/guard/rules/programs.rs:150-267, defines the `operands` and `long_or_short` closures, and has a nested match inside the cp|install|rsync|ln arm. The inline rsync value-flag list has 20 entries and install has 9, both built with `[&[...], values].concat()`. Not a bug; hoisting the lists to named consts is behaviour-preserving.
- **Impact**: Value-flag tables are buried 3 levels deep; two unrelated concerns (which operands a program writes; which flags take values) interleaved.
- **Refactor direction**: Hoist the rsync/install/cp value-flag lists to named consts next to the other *_VALUES tables and give each program family (cp-like, dd, curl-like, ...) its own small fn called from a thin match.
- **Severity & priority**: Medium · priority 30 · confidence 0.9
- **Status**: fixed

### `r4-complex-rustlib-6` — High parameter count: 7 positional args of mixed primitive types

- **Category**: Appropriate complexity
- **Pattern**: High parameter count: 7 positional args of mixed primitive types
- **Location**: crates/overlord-core/src/ticket_history.rs:293 slot_event_entry; also :251 merge_event_entry (6), :372 review_entry (6)
- **Evidence**: slot_event_entry(ts, kind:&str, detail:&str, slot_no, repo:&str, pr:Option<i64>, source:impl Into<String>): 7 params, three adjacent &str (kind, detail, repo) easily transposed; body is 68 logic lines with a ~20-arm string `match kind` building (Tier, text). review_entry and merge_event_entry share the (ts, repo, pr, ..., source) prefix.
- **Verification**: Verified: slot_event_entry at crates/overlord-core/src/ticket_history.rs:293 takes 7 params, three adjacent &str (kind, detail, repo), and its kind match has 15 string arms plus 3 merged arms (about 18 total, close to the stated ~20). merge_event_entry (251, 6 params) and review_entry (372, 6 params) share the ts/repo/pr/source prefix. Not a bug; splitting the kind match into an internal helper keeps the public signature, which avoids external callers.
- **Impact**: Silent argument transposition risk at call sites; adding an event kind edits a long string-keyed match.
- **Refactor direction**: Take a `SlotEvent<'a>{ts,kind,detail,slot_no,repo,pr}` struct (shared prefix with merge/review events as a `PrRef`), and split the kind match into `slot_text(kind, ...) -> Option<(Tier,String)>`.
- **Severity & priority**: Medium · priority 30 · confidence 0.9
- **Status**: partly fixed: public signature kept (caller merge/slots/rows.rs is another package's)

### `r4-design-api-2` — Duplicated logic (DRY): shared auth/limit OpenAPI responses spelled out per route

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): shared auth/limit OpenAPI responses spelled out per route
- **Location**: crates/overlord/src/api/routes/** #[utoipa::path(responses(...))] — e.g. api/routes/prompts.rs block_set (l.1283-1296) and block_reset (l.1315-1328); 25 route files
- **Evidence**: The response description "A session's mutation past its address's or its session's action bucket" (429) is written literally 98 times in 25 files (prompts.rs 16, plugins.rs 11, panel/todos.rs 9, ...); "A session's mutation without a listed Origin or its x-overlord-csrf" (403) 89 times in 25 files; "Missing or wrong bearer token, and no session" (401) 164 times. These describe behaviour of the single auth/gate layer (api/gate.rs, session auth), not of each handler.
- **Verification**: The gate response descriptions are repeated as literal strings across api/routes: the 429 text appears in 25 files and the 403 text in 25 files, as stated. The 401 text is in 37 files, not 25, and I did not verify the exact totals of 98, 89 or 164. Any gate wording change must be made at every attribute site, so this is a real maintenance cost (medium per the rubric). The refactor is not safe to do here: api/routes/artifacts.rs (429 at l.226 and l.269, 403 at l.222) is off-limits, and regenerating openapi.json needs a build to prove it stays byte-identical.
- **Impact**: Any change to the gate's behaviour or wording (a new auth mode, a renamed CSRF header, a different bucket rule) forces an edit at ~100 attribute sites across 25 files, and missed sites make the published openapi.json describe the gate inconsistently.
- **Refactor direction**: Define the shared gate responses once as types deriving `utoipa::IntoResponses` (e.g. `ReadGateResponses` for 401, `MutationGateResponses` for 401/403/413/429) next to api/gate.rs and reference them in each `responses(...)` list, keeping per-route 200/404/409/422 tuples; verify openapi.json is byte-identical after regeneration.
- **Severity & priority**: Medium · priority 30 · confidence 0.8
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-complex-orch-6` — Deep nesting and many branches in a loop

- **Category**: Appropriate complexity
- **Pattern**: Deep nesting and many branches in a loop
- **Location**: crates/overlord/src/swarm/reconcile.rs:648-740 reconcile_ticket
- **Evidence**: 92 lines, 5 params, ~16 decision points: if/else-if chain for `by`, `held` boolean of 4 terms, nested `if let (true, Some)` with inner closure-ish struct update `if v.live==Working && !turn_here`, then `for` → `if let Some(moved)` → `match` (depth 4) plus logging.
- **Verification**: swarm/reconcile.rs:648-740 reconcile_ticket is ~92 lines with ~15 decision points: the settling guard (:657), the 4-term held (:664-666), the if/else-if chain for by (:668-674), the held claim block with the Working→Idle rewrite (:675-693), and the facts loop with if let/match (:711-736). That puts it at the medium threshold. Extracting the claim step and the alert recording is behaviour-preserving if the log order is kept. Not a bug.
- **Impact**: The claim step and the alert-recording step are separate concerns yet share locals (`by`, `stall`); the 4-tuple fact table is built inline.
- **Refactor direction**: Extract `claim_if_held` returning (stall, by, nudged) and `record_alerts(c, ticket, facts, out)`; name `held` via a method on Row.
- **Severity & priority**: Medium · priority 28 · confidence 0.65
- **Status**: fixed

### `r4-complex-rustlib-7` — Duplicated spawn/stdin/stop-loop between sync and async runners

- **Category**: Appropriate complexity
- **Pattern**: Duplicated spawn/stdin/stop-loop between sync and async runners
- **Location**: crates/overlord-core/src/exec.rs:545-670 run (sync) and run_async
- **Evidence**: Both implement: spawn, stdin writer, capture stdout/err, Stopping::new, a ~15-line poll/select loop calling `stopping.advance(Instant::now(), aborted(call), status.is_some())`, post-loop reap with identical comments ('Unreaped only past the SIGKILL'), then ran(...). run_async is 66 logic lines, ~30 branches including a select! with four arms inside a loop.
- **Verification**: Verified: RealExec::run (sync) is at crates/overlord-core/src/exec.rs:555-602 and run_async at 603-~670. Both spawn, build a Stopping::new, call stopping.advance and use the same post-loop reap comment and ran(...) tail. The finding overstates the duplication: stdin is a thread in run but a select arm in run_async, capture() differs from read_into, and the select! has six arms, not four. Not a bug; extracting the shared Stopping setup and the reap/ran tail is behaviour-preserving, with the wait loops left per runtime.
- **Impact**: Stop/kill policy fixes must be applied twice; the two loops already diverge in details (sleep backoff vs select).
- **Refactor direction**: Extract the shared setup (spawn+stdin+capture+Stopping) and the post-loop reap/ran into helpers used by both; leave only the wait loop per runtime.
- **Severity & priority**: Medium · priority 25 · confidence 0.6
- **Status**: declined: what is shared is already helpers (command, Stopping, ran, cannot_start); the rest differs per runtime (stdin thread vs select arm, capture vs read_into, std vs tokio wait), and the failed-reap paths differ (sync returns before `settled` so Stopping's Drop kills the group; async marks it settled first), so a shared tail would change one of them.

### `r4-design-orch-5` — Unnecessary indirection (KISS): a transitional alias left after its reason expired

- **Category**: Design principle adherence
- **Pattern**: Unnecessary indirection (KISS): a transitional alias left after its reason expired
- **Location**: crates/overlord/src/merge/train/lifecycle.rs L77-78 (`pub use ensure_train_for_slot as train_for_slot`)
- **Evidence**: The doc comment reads: 'The name `cli/merge.rs` calls [`ensure_train_for_slot`] by, until that file is free to edit.' The round-4 brief lists cli/merge.rs as newly free, so the alias now just gives one function two names. Previously reported as r2-design-orch-4 (deferred: github-app-overlordd).
- **Verification**: merge/train/lifecycle.rs:77-78 keeps `pub use ensure_train_for_slot as train_for_slot`, and its comment says the alias stays until cli/merge.rs is free to edit. cli/merge.rs is not off-limits, and its only use is at L1161. The fix is trivial: rename that call and delete the alias.
- **Impact**: Two names for one concept, which goes against the codebase's one-name-per-concept convention. Readers grepping one name miss the call sites that use the other.
- **Refactor direction**: Make cli/merge.rs call ensure_train_for_slot and delete the pub use alias and its comment.
- **Severity & priority**: Low · priority 60 · confidence 0.95
- **Status**: fixed

### `r4-clarity-node-1` — Magic value with stale explanation (named constant bypassed)

- **Category**: Code clarity
- **Pattern**: Magic value with stale explanation (named constant bypassed)
- **Location**: crates/overlord/src/node/approval.rs:556-557 (decide, OpBody for the approved run)
- **Evidence**: `// No lease exists before replica leases (plan T8): the node checks no epoch yet.` then `epoch: 0`. Replica leases now exist (node/lease.rs: check, check_op, EpochFloor), and node/lease.rs:332 defines `pub const NO_LEASE: Epoch = Epoch(0)` documented as 'The epoch of an op that carries no lease (an approved `run`, which needs none)'. approval.rs is the only producer of a zero epoch and the only site not using NO_LEASE (rg 'epoch: 0|Epoch(0)|NO_LEASE').
- **Verification**: approval.rs:556-557 writes `epoch: 0` with a comment saying leases don't exist yet (plan T8), while lease.rs:332 defines NO_LEASE = Epoch(0) and EpochFloor lets it through at lease.rs:339. The comment is stale and the literal duplicates the sentinel; not a behaviour bug since the values match. Replacing with NO_LEASE.0 and a correct comment preserves behaviour.
- **Impact**: The comment says leases do not exist yet and that the node checks no epoch, both false now (EpochFloor::admit checks every op except NO_LEASE). A reader of the approval flow cannot see that 0 is the deliberate 'no lease' sentinel EpochFloor lets through; changing NO_LEASE would silently desync this literal.
- **Refactor direction**: Write `epoch: NO_LEASE.0` (or give OpBody construction the Epoch) and replace the comment with the real reason: an approved run carries no lease, see lease::NO_LEASE.
- **Severity & priority**: Low · priority 55 · confidence 0.95
- **Status**: fixed

### `r4-react-arch-1` — Rule 18: an SPA route has no loader, so its reads start on mount and preload-on-intent never warms them

- **Category**: react-architecture
- **Pattern**: Rule 18: an SPA route has no loader, so its reads start on mount and preload-on-intent never warms them
- **Location**: web/src/routes/_authed/settings.tsx:16-42 (Route); read at packages/core/src/settings/settingsPage.ts:163 (useSettingsPage -> useQuery(settingsQuery(project))), web/src/features/settings/MarketplaceToken.tsx:41
- **Evidence**: settings.tsx declares validateSearch, beforeLoad and component but no loader/loaderDeps; beforeLoad only calls ensureQueryData(settingsQuery) for a legacy `tab` link and then redirects. The page's own read, useQuery(settingsQuery(project)) inside useSettingsPage (called from SettingsPage.tsx:146), therefore starts on mount. Every other data page under _authed warms its query in a loader with the comment 'Warmed, not awaited': browser.tsx:13, processes.tsx:19, memory.tsx:18, roles.tsx:16, schedules.tsx:16, inbox.tsx:37, index.tsx:38, tasks.tsx; main.tsx sets defaultPreload: "intent", which only helps routes that have a loader. Unlike setup (refuted in round 2 as r2-react-arch-2), the settings read is not the shell's polled snapshot, so nothing else warms it.
- **Verification**: web/src/routes/_authed/settings.tsx:16-42 declares validateSearch, beforeLoad and component but no loader/loaderDeps; beforeLoad only reads settingsQuery for a legacy ?tab redirect. The page's read useQuery(settingsQuery(project)) at packages/core/src/settings/settingsPage.ts:163 thus starts on mount, while browser/inbox/index/memory/processes/roles/schedules/tasks/sessions.$name all warm in a loader and main.tsx:42 sets defaultPreload 'intent', which only runs loaders. Adding loaderDeps+loader with void prefetchQuery is behaviour-preserving apart from earlier fetch timing; settings.tsx is not off-limits.
- **Impact**: Hovering or focusing a Settings link starts no request, so the page draws its wait state on every cold open, and the route is the one data page that breaks the 'loader warms what the page reads' convention a reader of routes/ relies on. Same defect class as round 2's r2-react-arch-1 (sessions.$name), fixed there.
- **Refactor direction**: Add `loaderDeps: ({ search }) => ({ project: search.project })` and `loader: ({ context, deps }) => { void context.queryClient.prefetchQuery(settingsQuery(deps.project)); }` to the settings route, matching the other routes; behaviour of the page is unchanged.
- **Severity & priority**: Low · priority 55 · confidence 0.9
- **Status**: ticket: quality-r4-minor-bugs (behaviour change: a loader changes fetch timing)

### `r4-dead-rustlib-3` — Unreferenced exported type (round-3 r3-dead-rustlib-1, deferred then; guard/mod.rs is now free)

- **Category**: Dead code and unused artifacts
- **Pattern**: Unreferenced exported type (round-3 r3-dead-rustlib-1, deferred then; guard/mod.rs is now free)
- **Location**: crates/overlord-core/src/guard/mod.rs GitCall (l.321-326)
- **Evidence**: `rg -n -w GitCall crates` returns only the definition at guard/mod.rs:323. No production, test or testkit code builds it, matches on it or imports it. The git call is carried by the Run::Git { sub, args, cwd } variant right below it (l.339-344), which has the same fields plus cwd.
- **Verification**: pub struct GitCall at crates/overlord-core/src/guard/mod.rs:323 has no reference anywhere in the repo except old scan docs. Run::Git { sub, args, cwd } at guard/mod.rs:339-344 is the git call representation the code uses. guard/mod.rs is no longer in held4.tsv or offlimits4.md, so the struct can now be deleted and nothing else changes.
- **Impact**: Two shapes stand for 'a resolved git subcommand', and only one is used. A reader or agent extending the guard may wire the dead struct in by mistake.
- **Refactor direction**: Delete the GitCall struct. Run::Git stays the single representation. Behaviour does not change.
- **Severity & priority**: Low · priority 50 · confidence 0.97
- **Status**: fixed

### `r4-design-orch-2` — Duplicated logic with drift: admin_grants inlines the ladder refusals twice, and request matches raw level strings instead of ladder::stance

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic with drift: admin_grants inlines the ladder refusals twice, and request matches raw level strings instead of ladder::stance
- **Location**: crates/overlord/src/merge/admin_grants.rs grant (L160-176) and request (L235-250); compare crates/overlord/src/merge/push_grants.rs nothing_to (L149-160)
- **Evidence**: push_grants factors the off/on refusal into nothing_to(level, what), which matches on stance(level) and is used by grant and request. admin_grants writes the same two refusals out twice. grant matches stance(level) (Stance::Allow/Refuse). request matches the literal strings "off" and "on", with `_ => {}` for everything else, so it bypasses ladder::stance. stance() documents that 'an unknown level refuses, as on does', but request lets such a level fall through to recording a request.
- **Verification**: admin_grants.rs request (L236-248) matches the literal strings "off" and "on" with `_ => {}`, while grant (L166-178) uses stance(). push_grants.rs factors both refusals into nothing_to (L149-160). This is not a live BUG: ladder.rs:162-164 level() returns only a known level and falls back to `on`, so an unknown level cannot reach request today. It is drift risk only. A nothing_to helper produces the same error texts, because `is `{level}`` prints `on` exactly as the literal does.
- **Impact**: The two verbs in one module disagree on how a level is classified. A level added to or renamed in ladder.rs is handled by grant but not by request, and the refusal texts have to be edited in two places.
- **Refactor direction**: Add a nothing_to(level, what) to admin_grants, as push_grants has (or share one in ladder.rs that takes the setting name and the act's wording). Call it from grant and request so both go through stance().
- **Severity & priority**: Low · priority 50 · confidence 0.9
- **Status**: fixed

### `r4-arch-api-2` — Compatibility re-export shim left by a move: two import paths for the audit trail, CLI reaching it through the HTTP layer

- **Category**: Architecture coherence
- **Pattern**: Compatibility re-export shim left by a move: two import paths for the audit trail, CLI reaching it through the HTTP layer
- **Location**: crates/overlord/src/api/auth/mod.rs:1-4,12 (pub use crate::audit; pub use crate::digest::{base64url, same_bytes}); importers via api: cli/credential.rs:30, cli/node.rs:25, api/gate.rs:18, api/routes/auth.rs:18-19, api/routes/panel/todos.rs:10, api/routes/vault.rs:15; direct: cli/config.rs:11, cli/vigie.rs:11, terminal/mod.rs:28, retention.rs:21
- **Evidence**: Round 3 (r3-arch-api-1) moved the audit trail to crate::audit, but api/auth/mod.rs re-exports it 're-exported here for its web callers', and also re-exports crate::digest helpers. Six modules still import `crate::api::auth::audit::{AuditEntry, audit}` (two of them CLI modules), while cli/config.rs and cli/vigie.rs import `crate::audit` directly: the same function has two canonical paths, and cli depends on api::auth only to reach a top-level module.
- **Verification**: api/auth/mod.rs:4 and :12 re-export crate::audit and crate::digest::{base64url,same_bytes}. cli/credential.rs:30, cli/node.rs:25, api/gate.rs:18, api/routes/auth.rs:18-19, api/routes/panel/todos.rs:10 and api/routes/vault.rs:15 go through the api path while cli/config.rs:11 and cli/vigie.rs:11 use crate::audit directly. Repathing the importers and deleting the two pub use lines is a pure import change.
- **Impact**: The moved ownership is invisible at call sites; readers and agents cannot tell which path is canonical, and the CLI keeps a dependency edge into the web-auth module that the round-3 fix meant to remove.
- **Refactor direction**: Point the six importers at `crate::audit` and `crate::digest` and delete the two `pub use` lines from api/auth/mod.rs (clean cutover, no alias).
- **Severity & priority**: Low · priority 45 · confidence 0.9
- **Status**: fixed

### `r4-clarity-api-1` — Misleading names: SessionPane.session holds a 'running' marker, not a session; the session file sits in env_session behind a one-value kind string

- **Category**: Code clarity
- **Pattern**: Misleading names: SessionPane.session holds a 'running' marker, not a session; the session file sits in env_session behind a one-value kind string
- **Location**: crates/overlord/src/session_host.rs:34-51 (struct SessionPane, fields session/env_session), :27-31 (PaneSession), :128-136 (pane_session), :315-325 (RpcHost::status)
- **Evidence**: RpcHost::status sets `session: status.filter(|s| s.running).map(|_| PROGRAM.to_owned())` (session_host.rs:317), so the field holds the constant "overlord" when the child runs. Its doc still says it holds `agent` (line 37). The real session file goes in `env_session: Some(PaneSession { kind: Some("path"), value })` (318-324), and "path" is the only kind ever written, read back only by pane_session (131). Consumers use `.session.is_some()` as a 'child running' flag: mcp_auth/pass.rs:204, reviewer/held.rs:158, swarm/restart.rs:260, swarm/set_model.rs:514,651, swarm/set_model/stop_agent.rs:43, swarm/status.rs:411,622. Elsewhere in the crate `session` means the session's name (every SessionHost method parameter).
- **Verification**: session_host.rs:317 sets SessionPane.session to PROGRAM ("overlord") when running, while its doc at :37 says `agent`; the file path sits in env_session wrapped in PaneSession with only kind "path" ever written (:318-324) and checked at :131. Consumers use `.session.is_some()` as a running flag (restart.rs:260, status.rs:411/622, set_model.rs:651, stop_agent.rs:43, mcp_auth/pass.rs:204), and set_model.rs:511/658 read env_session.value directly, bypassing the kind check. Pure naming/clarity, so low by the rubric; rename to running: bool / session_file is mechanical and behaviour-preserving.
- **Impact**: A reader or new caller who takes `pane.session` to be a session name or file gets the constant "overlord". The doc names a value that never occurs, and the session file is behind a wrapper with a kind tag that does nothing.
- **Refactor direction**: Replace `session: Option<String>` with `running: bool` (or `agent_running`), and replace `env_session: Option<PaneSession>` with `session_file: Option<String>`. Delete PaneSession and the "path" literal, simplify pane_session, then update the eight consumers and orchestrator/keep.rs:360. Behaviour stays the same.
- **Severity & priority**: Low · priority 45 · confidence 0.9
- **Status**: partly fixed: the field renames are deferred

### `r4-clarity-web-2` — Magic number repeated: upload limit as prose literal

- **Category**: Code clarity
- **Pattern**: Magic number repeated: upload limit as prose literal
- **Location**: web/src/features/chat/ComposerMenus.tsx:65 and :84
- **Evidence**: The strings 'up to 100 MB' and 'any file up to 100 MB' hard-code the limit, while packages/core/src/chat/files.ts:11 defines UPLOAD_MAX = 100 * 1024 * 1024 (mirroring UPLOAD_BODY_MAX in the daemon) and uploadRefusal enforces it.
- **Verification**: ComposerMenus.tsx:65 and :84 hard-code '100 MB'. packages/core/src/chat/files.ts:11 defines UPLOAD_MAX, and files.ts:33 already formats it with sizeWords. Deriving the label from UPLOAD_MAX keeps the text unchanged as long as sizeWords(UPLOAD_MAX) renders '100 MB'; check that before switching.
- **Impact**: Changing UPLOAD_MAX leaves the menu text stating the old limit; nothing links the two.
- **Refactor direction**: Format the label from UPLOAD_MAX (e.g. a small `uploadLimitLabel()` exported from core/chat/files.ts) and use it in both strings.
- **Severity & priority**: Low · priority 45 · confidence 0.95
- **Status**: fixed

### `r4-dead-rustlib-1` — Unreferenced export with private helpers that exist only for it

- **Category**: Dead code and unused artifacts
- **Pattern**: Unreferenced export with private helpers that exist only for it
- **Location**: crates/overlord-core/src/github.rs open_prs (l.543-573), OpenPrJson (l.531-538), OPEN_PR_LIMIT (l.540-541)
- **Evidence**: `rg -n -w open_prs crates` returns only the definition at github.rs:544, with no caller in production, tests or testkit. OpenPrJson and OPEN_PR_LIMIT are read only inside open_prs. The OpenPr struct (l.522-529) is still used: merge/gh_batch.rs:12,55,252 now builds OpenPr from its batched GraphQL read, which replaced this `gh pr list --state open` path. `git log -S'open_prs('` shows only the initial snapshot commit.
- **Verification**: A word-boundary rg across the repo finds open_prs only at its definition (crates/overlord-core/src/github.rs:544), with no callers in production, tests or testkit. OpenPrJson (github.rs:533) and OPEN_PR_LIMIT (github.rs:541) are used only inside open_prs. OpenPr must stay: merge/gh_batch.rs:12,252, store/task_links.rs:14 and swarm/pr_set.rs:12 use it. github.rs is not held, so deleting the three items keeps behaviour unchanged.
- **Impact**: About 35 lines of gh-reading code look like a supported way to list open PRs (it has its own 300-row cap), but nothing runs them. A reader looking for how open PRs are fetched finds two paths with different limits and fields, and only gh_batch is live.
- **Refactor direction**: Delete open_prs, OpenPrJson and OPEN_PR_LIMIT. Keep OpenPr, because gh_batch uses it. Behaviour does not change.
- **Severity & priority**: Low · priority 45 · confidence 0.97
- **Status**: fixed

### `r4-react-core-1` — RC-14/RC-08: ref written during render as a latest-value mirror (compiler `refs` diagnostic)

- **Category**: react-core
- **Pattern**: RC-14/RC-08: ref written during render as a latest-value mirror (compiler `refs` diagnostic)
- **Location**: web/src/features/browser/BrowserLiveView.tsx BrowserScreen, lines 147-149 (heldNow) and onWheel effect 193-217
- **Evidence**: `const heldNow = useRef(held); heldNow.current = held;` runs at the top level of BrowserScreen's body (l.148-149). It is the only render-time ref write in web/src (rg '^ \w+\.current = ' over in-scope files finds just this line). Its only reader is the wheel listener in the mount-only effect (l.193-217, deps []). The same component already uses useEffectEvent for this purpose (syncTitle, l.153). React 19.3 with reactCompilerPreset is on (web/vite.config.ts), and the compiler rejects ref writes during render, so BrowserScreen is left uncompiled.
- **Verification**: BrowserLiveView.tsx:148-149 writes heldNow.current = held at the top of the render body, and its only reader is the mount-only wheel listener (l.193-217). The same component already uses useEffectEvent for syncTitle (l.153), and reactCompilerPreset is on (web/vite.config.ts:59), so the component is likely skipped by the compiler. The practical runtime impact is negligible: held is derived from committed state, so this is an idiom inconsistency plus a compiler bailout, not a measurable maintenance cost, hence low. Reading held through a useEffectEvent keeps the listener mount-only and preserves behaviour.
- **Impact**: Render is impure: StrictMode and concurrent renders can write a value that is never committed. The React Compiler skips the whole BrowserScreen component without any visible signal. The file uses two different idioms for the same latest-value need.
- **Refactor direction**: Delete heldNow. Inside the wheel effect, read `held` through an Effect Event, `const isHeld = useEffectEvent(() => held)`, or move the whole onWheel body into a useEffectEvent and register `(e) => onWheel(e)`. This matches syncTitle and keeps the listener mount-only.
- **Severity & priority**: Low · priority 45 · confidence 0.9
- **Status**: fixed

### `r4-state-daemon-4` — Poison-tolerant locking bypasses the crate's shared helper

- **Category**: State management
- **Pattern**: Poison-tolerant locking bypasses the crate's shared helper
- **Location**: crates/overlord/src/ci_main/pass.rs: fn lock (l.156-158); crates/overlord/src/plugins/github.rs: GithubReads::take (l.55), client (l.75); crates/overlord/src/config/settings.rs l.86-106; crates/overlord/src/config/daemon.rs l.244
- **Evidence**: locks.rs states 'The crate's one way to take a std mutex' (`crate::locks::lock`). ci_main/pass.rs defines a private `fn lock(db: &Mutex<Db>)` duplicating it verbatim and shadowing the name; plugins/github.rs and config/daemon.rs inline `.lock().unwrap_or_else(PoisonError::into_inner)`.
- **Verification**: locks.rs:6-7 is the shared helper, but ci_main/pass.rs:156-158 redefines a private fn lock verbatim, as do cli/merge.rs:54, cli/upgrade.rs:88, merge/attach.rs:32 and github_app/mod.rs:369. Inline .lock().unwrap_or_else(PoisonError::into_inner) appears at config/daemon.rs:244 and elsewhere. Replacing these with crate::locks::lock changes nothing observable.
- **Impact**: Two conventions for the same act; a reader of ci_main/pass.rs sees a local `lock` that looks like the shared one but is not, and a change of poison policy in locks.rs misses these sites.
- **Refactor direction**: Replace the private `fn lock` and the inline calls with `crate::locks::lock` (RwLock sites in settings.rs can get a matching `locks::read`/`write` helper if wanted).
- **Severity & priority**: Low · priority 45 · confidence 0.9
- **Status**: partly fixed: same remainder as r4-design-daemon-4

### `r4-arch-api-4` — Leaky abstraction: CLI verb reimplements the host-file access policy from HTTP-layer parts

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: CLI verb reimplements the host-file access policy from HTTP-layer parts
- **Location**: crates/overlord/src/cli/verbs.rs:14 (use crate::api::files::{image_roots, under}), doc_path l.200-222; crates/overlord/src/api/files.rs image_roots l.141
- **Evidence**: `doc_path` (pin --doc) rebuilds the file-panel policy itself: canonicalize, is_file, then `roots.iter().any(|root| under(path, root))` over api::files::image_roots, but without the deny list (SECRET_FILES, DB_FILE) and single-descriptor read that api/files.rs applies for the same 'roots the user's file panel opens'. Round-3 r3-arch-api-4 was marked 'partly fixed: doc_path still repeats the root filter'; still present.
- **Verification**: cli/verbs.rs:14 imports api::files::{image_roots, under}, and doc_path (verbs.rs:204-222) rebuilds the canonicalize, is_file and root filter itself without the denied_name/denied_state/DENIED_DIRS checks of api/files.rs:166-200. The policy exists twice in two layers and the copies already differ. A shared transport-free check with doc_path keeping its refusal text is feasible; files are not off-limits.
- **Impact**: The 'which host files may a session point the user at' rule exists in two copies in two layers, and the CLI depends on the HTTP module for it; a change to the roots or deny list must be mirrored by hand and the two already differ (deny list).
- **Refactor direction**: Expose one transport-free check in a non-HTTP module (e.g. a `host_files::allowed(db, env, path) -> Result<PathBuf, Refusal>` that api/files.rs and cli/verbs.rs both call), and have doc_path map its Refusal to Error::refused with its current text.
- **Severity & priority**: Low · priority 40 · confidence 0.8
- **Status**: declined: behaviour change

### `r4-arch-orch-5` — Compatibility re-export aliases between store and merge::slots (re-report of r2-arch-orch-4 and r3-arch-orch-2; consumers now free)

- **Category**: Architecture coherence
- **Pattern**: Compatibility re-export aliases between store and merge::slots (re-report of r2-arch-orch-4 and r3-arch-orch-2; consumers now free)
- **Location**: crates/overlord/src/merge/slots/mod.rs:46-49 (pub use store::sessions::orchestrator_name; store::tickets::{ticket_id_of, ticket_session_of, ticket_slug_of as slug_of_ticket}); store/task_links.rs:279 (pub use crate::merge::slots::prs_of_ticket as merge_slot_prs); consumers cli/merge.rs:78, guard/facts.rs:17, merge/land.rs:560, swarm/pr_facts.rs:193
- **Evidence**: merge/slots/mod.rs comment: 'Ticket and session lookups live in `store`; these paths stay because the guard and `cli/merge.rs` import them here.' Exactly 3 call sites use the merge path (cli/merge.rs:78 slug_of_ticket, guard/facts.rs:17 ticket_session_of, land.rs:560 orchestrator_name), while cli/review.rs:17 imports ticket_slug_of from store directly. In the other direction store/task_links.rs:279 re-exports merge::slots::prs_of_ticket as merge_slot_prs for one caller, swarm/pr_facts.rs:193. All consumers are free now.
- **Verification**: merge/slots/mod.rs:45-49 re-exports store lookups, renaming ticket_slug_of as slug_of_ticket; the only users of the merge path are cli/merge.rs:78, guard/facts.rs:17 and land.rs:560. store/task_links.rs:279 re-exports merge::slots::prs_of_ticket as merge_slot_prs, used at swarm/pr_facts.rs:193 and tests/passes.rs:1904. Deleting the aliases and re-pointing these few imports, including the test import, changes no behaviour, and no consumer is held.
- **Impact**: Two functions each have two names in two modules (ticket_slug_of/slug_of_ticket, prs_of_ticket/merge_slot_prs); greps miss call sites and each alias adds a spurious store<->merge edge.
- **Refactor direction**: Delete both shims; point cli/merge.rs, guard/facts.rs and merge/land.rs at crate::store::{tickets,sessions}, and swarm/pr_facts.rs at crate::merge::slots::prs_of_ticket.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `r4-clarity-api-7` — Magic numbers: seconds-to-milliseconds factor still inlined beside the shared clock::to_ms (r3-clarity-api-4 leftovers, files now free)

- **Category**: Code clarity
- **Pattern**: Magic numbers: seconds-to-milliseconds factor still inlined beside the shared clock::to_ms (r3-clarity-api-4 leftovers, files now free)
- **Location**: crates/overlord/src/cli/guard.rs:252 (run_process_request), :281 (file_queue); cli/jobs.rs:65 (untrack_verb)
- **Evidence**: overlord_core::clock::to_ms (clock.rs:83) now exists and is used by api/routes/{accounts,files,reads,panel/processes}.rs, api/topics.rs and guard/host.rs. These three sites still write `clock.now() * 1000.0` / `ctx.now * 1000.0`.
- **Verification**: overlord_core::clock::to_ms (clock.rs:83-85) is exactly `seconds * 1000.0`; cli/guard.rs:252,281 and cli/jobs.rs:65 still inline `* 1000.0`. Replacing with to_ms is identical arithmetic; trivial inconsistency.
- **Impact**: The round-3 fix left an inconsistency: the unit conversion is named in most of the slice but bare in these three places, so readers cannot rely on grepping to_ms for every conversion.
- **Refactor direction**: Replace the three `* 1000.0` with `to_ms(..)`.
- **Severity & priority**: Low · priority 40 · confidence 0.95
- **Status**: fixed

### `r4-clarity-daemon-6` — Duplicated unit conversion with repeated lint allows

- **Category**: Code clarity
- **Pattern**: Duplicated unit conversion with repeated lint allows
- **Location**: crates/overlord/src/mcp_auth/login.rs:219-222 now_ms; crates/overlord/src/mcp_auth/probe.rs:183-184, 322
- **Evidence**: `(self.clock.now() * 1000.0) as i64` written three times in mcp_auth, each under `#[allow(clippy::cast_possible_truncation, clippy::as_conversions)]`; login.rs already has a private `now_ms`.
- **Verification**: `(self.clock.now() * 1000.0) as i64` appears in login.rs:221 (private now_ms, with an allow at :219) and twice inline in probe.rs:184 and :322, each under the cast allow. A shared helper in mcp_auth gives identical values.
- **Impact**: The seconds->milliseconds clock conversion is re-derived inline; the magic 1000.0 and lint suppression multiply.
- **Refactor direction**: Move `now_ms(clock)` to one shared helper in mcp_auth and call it from probe.rs.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `r4-clarity-orch-4` — Stringly typed value re-matched against literals after an enum exists

- **Category**: Code clarity
- **Pattern**: Stringly typed value re-matched against literals after an enum exists
- **Location**: crates/overlord/src/swarm/waiting_on.rs Row.pr_checks (147), rows() 169-171, one() 341-354
- **Evidence**: `link_verdict(...)` returns `PrChecks`, which rows() immediately converts with `.map(PrChecks::as_str)` into `Option<&'static str>`, and one() matches `Some("fail")` and `Some("pending")`; the doc comment on the field lists the valid words (`pass`, `fail`, `pending`, `none`).
- **Verification**: swarm/waiting_on.rs:147 stores `Option<&'static str>`, filled at :170 via `.map(PrChecks::as_str)` and matched as `Some("fail")`/`Some("pending")` at :341-354. PrChecks (overlord-core/src/github.rs:92) is Copy+PartialEq. Keeping `Option<PrChecks>` and matching the variants is a small local change that preserves behaviour.
- **Impact**: A misspelt literal compiles and silently never matches; the legal values live only in a comment.
- **Refactor direction**: Keep `Option<PrChecks>` in Row and match `Some(PrChecks::Fail)` / `Some(PrChecks::Pending)`.
- **Severity & priority**: Low · priority 40 · confidence 0.95
- **Status**: fixed

### `r4-clarity-rustlib-1` — Comments written against a removed TypeScript implementation (legacy narration)

- **Category**: Code clarity
- **Pattern**: Comments written against a removed TypeScript implementation (legacy narration)
- **Location**: overlord-core/src: state.rs (module doc line 3, parse_ts doc ~301, 'LIVE_TABLE' in overlord-db/src/state/kinds.rs:27), compare.rs:1-3, clock.rs:4, ids.rs:9,16,48, json.rs:3-12, redact.rs:7,63, exec.rs:350, main_only.rs:9, guard/mod.rs:16,124,134, guard/rules/code.rs:4, guard/rules/dispatch.rs:1184,1298
- **Evidence**: About 40 non-test doc comments explain behaviour as a deviation from 'TS' ('as TS does', 'where TS let it throw', 'TS `Verdict`', 'Bun's words (TS quoted e.message of Bun.spawn)', 'TS reads $HOME once at import', `LIVE_TABLE`). The TS tree is not in the repo (no src/*.ts, no test/ dir), so a reader cannot resolve any of these references. A few go further: dispatch.rs:1184 documents a regex for `cli/main.ts` that no longer exists.
- **Verification**: TS/Bun narration is present in non-test docs: state.rs:3 ('TS reads $HOME once at import'), state.rs:301 ('as TS does'), clock.rs:4, exec.rs:350, guard/mod.rs:16,124,134, ids.rs:9,16,48, and dispatch.rs:1184-1187 documents/matches `cli/main.ts`, a file absent from the repo. Some references (compare.rs:1-3, json.rs:3-12, date_utc) describe the real JS-compatible contract, so only part is legacy. Comment-only clarity issue: Low, not Medium; rewriting docs is behaviour-preserving (the dispatch.rs main.ts matcher itself should be left alone or only its doc reworded).
- **Impact**: The reader must know a deleted codebase to understand the contract. Comments should give the why in this codebase's own terms; these state history, and they rot.
- **Refactor direction**: Rewrite each doc to state the behaviour itself (for example 'UTF-16 code unit order, so it matches JS/Python sort', 'a probe failure is a ProbeError, never a panic'). Keep the JS-semantics explanation where it is the actual contract (compare, json, date). Drop references to TS file names, 'Task N', 'the plan' and 'Deviation N'.
- **Severity & priority**: Low · priority 40 · confidence 0.85
- **Status**: fixed

### `r4-complex-api-8` — Verb mixing query, sorting, JSON mode and text rendering

- **Category**: Appropriate complexity
- **Pattern**: Verb mixing query, sorting, JSON mode and text rendering
- **Location**: crates/overlord/src/cli/merge.rs: status (l.706-~795, ~91 lines)
- **Evidence**: One fn: filters by repo case-insensitively three separate times (places, json slots, declared trains), 5-key sort comparator, early-return --json branch computed from a different source, builds declared-train lines with a nested if/else inside a format! argument, and a per-place match with nested `if p.pr.is_some() { ... p.pr.unwrap_or(0) ... }` (is_some followed by unwrap_or). 14 branches.
- **Verification**: cli/merge.rs:707-795 `status` repeats the predicate `repo_filter.is_none_or(|r| x.repo.eq_ignore_ascii_case(r))` three times (l.716, 729, 738). l.765-766 uses `p.pr.is_some()` then `p.pr.unwrap_or(0)` where `if let Some(pr)` would do. Output formatting and querying share one ~90-line function. Extracting `matches_repo` and the line builders, and using `if let`, preserves the output exactly.
- **Impact**: Output format changes touch query logic; the repo-filter predicate is triplicated.
- **Refactor direction**: Extract `matches_repo(filter, repo)`, `declared_train_line(t)`, `place_line(p)`; use `if let Some(pr) = p.pr` in place of is_some/unwrap_or.
- **Severity & priority**: Low · priority 40 · confidence 0.85
- **Status**: fixed

### `r4-design-node-3` — Duplicated logic (DRY): inline poison-tolerant locking bypasses crate::locks::lock across the node slice

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): inline poison-tolerant locking bypasses crate::locks::lock across the node slice
- **Location**: crates/overlord/src/node/link.rs (19 sites, e.g. transfer_done l.831-836, transfer_ended l.839-844), node/placed.rs (5), node/node_exec.rs (4, e.g. Execs::waiting l.250, capture l.311), node/identity.rs (3), node/offline.rs (3), node/move.rs (3), node/approval.rs (2), vault/mod.rs (2, l.90,94), vault/run.rs (2), plus single sites in follow, mesh_relay, mirror, node_vault, node_vault/fake, session, tail, transfer, uplink, upgrade/advise, upgrade/handlers, mimic/node_keys, browser/http, github_app/daemon, github_app/mod; and a private copy fn lock in node/mesh_relay.rs l.31-33
- **Evidence**: crate::locks::lock is documented as 'The crate's one way to take a std mutex' and is its exact body (mutex.lock().unwrap_or_else(PoisonError::into_inner)); rg finds about 57 inline copies in this slice and zero uses of crate::locks::lock in node/, vault/, upgrade/, mimic/, browser/, github_app/. mesh_relay.rs even re-declares the helper locally. This continues r3-design-daemon-3 into the newly free node/vault areas.
- **Verification**: Many sites write .lock().unwrap_or_else(PoisonError::into_inner) inline, e.g. node/link.rs:320,458,485, vault/mod.rs:90,94, vault/run.rs:102,125, upgrade/advise.rs:101. mesh_relay.rs:31-33 re-declares a private lock helper, while crate::locks::lock (locks.rs:6) already exists. rg finds no use of crate::locks::lock in node/, vault/ or upgrade/. The replacement is mechanical and behaviour-identical.
- **Impact**: Two conventions for one concept; readers must check each site is the tolerant form, and a change to lock policy misses the copies.
- **Refactor direction**: Replace each `.lock().unwrap_or_else(PoisonError::into_inner)` with crate::locks::lock(&m) and delete mesh_relay's local lock.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `r4-design-orch-6` — Duplicated logic (DRY): ticket queries written as raw SQL in swarm and merge beside the store::tickets accessors

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): ticket queries written as raw SQL in swarm and merge beside the store::tickets accessors
- **Location**: crates/overlord/src/swarm/start.rs mark_started (L71-77); crates/overlord/src/swarm/dispatch.rs (L97-101); crates/overlord/src/merge/push_grants.rs ticket_line (L382-388); crates/overlord/src/ci_main/pass.rs (L171) vs crates/overlord/src/store/tickets.rs ticket_session_of (L343), newest_open_with_prefix (L82-91)
- **Evidence**: swarm/start.rs mark_started runs `SELECT session FROM subjects WHERE workspace=? AND slug=?`, the same statement as store::tickets::ticket_session_of, which returns Option<String> with the same flatten. swarm/dispatch.rs checks that a slug exists with its own `SELECT 1 FROM subjects` query. merge/push_grants.rs ticket_line selects the session's newest open ticket with `SELECT slug FROM subjects WHERE workspace AND session AND closed_ts IS NULL ORDER BY created_ts DESC LIMIT 1`, and the same shape is written again in store/tickets.rs:90 (newest_open_with_prefix) and ci_main/pass.rs:171. Round 3 fixed the same pattern for the main-session lookup (r3-design-orch-6).
- **Verification**: swarm/start.rs:69-76 is word for word the query of store::tickets::ticket_session_of (tickets.rs:343-352), including the flatten. ci_main/pass.rs:167-181 open_ticket duplicates newest_open_with_prefix (tickets.rs:82-94) exactly, apart from the struct it builds. push_grants.rs:379-386 and the existence check at swarm/dispatch.rs:94-101 are further raw subjects queries. Routing them through store accessors keeps the same SQL and results.
- **Impact**: The meaning of an open ticket (closed_ts IS NULL), the newest-first order and the column set are repeated in several modules outside the store. A change to ticket lifecycle columns has to find every raw copy.
- **Refactor direction**: Call ticket_session_of in mark_started. Add store::tickets::newest_open_slug_of_session and a ticket_exists, and use them in push_grants.rs, ci_main/pass.rs and dispatch.rs.
- **Severity & priority**: Low · priority 40 · confidence 0.85
- **Status**: partly fixed: the store accessor additions and their merge/ci_main callers are outside this package

### `r4-state-daemon-1` — Mutable global registry (singleton with mutable state) for a single static source

- **Category**: State management
- **Pattern**: Mutable global registry (singleton with mutable state) for a single static source
- **Location**: crates/overlord/src/config/settings.rs: static SLOTS (l.82), register_slot (l.85), slot/slots (l.92-107); registered from cli/mod.rs registry (l.908-913)
- **Evidence**: `static SLOTS: RwLock<BTreeMap<Slot, Arc<dyn SlotSource>>>` is a process-wide registry written at runtime by `register_slot`. The `Slot` enum has exactly one variant (`Schedules`, l.50-53) and the only production writer is `cli::registry(env)` (cli/mod.rs:910), a function whose name and return type say it builds a verb Registry but which also mutates this global. `settings()`/`set_setting` (l.639, l.718) silently return no Schedules rows when nothing registered. Three test files must repeat the registration before every test (tests/api_settings.rs:109, tests/config_settings.rs:1222, tests/vigie_settings.rs:39), and config_settings.rs:1220 documents that every test must register the same source so parallel tests do not see each other's slot. The module doc (l.9-10) still says 'Three are filled ... Schedules (11) and Scout (14)'; only one exists.
- **Verification**: The global registry is real: static SLOTS (config/settings.rs:82) has one Slot variant (l.50-53) and is filled only from cli::registry (cli/mod.rs:910-913). Three tests re-seed it (tests/config_settings.rs:1222, api_settings.rs:109, vigie_settings.rs:39). The module doc at settings.rs:9-10 is stale: it says 'Three ... Schedules (11) and Scout (14)'. The slot is a deliberate layering inversion, so the impact is low, not medium. Passing sources explicitly, or calling CronSettings directly, is a behaviour-preserving fix.
- **Impact**: Settings output depends on hidden, order-dependent process state: any entry point that reads settings without first going through `cli::registry` (a new binary, a test, a tool) loses the Schedules section with no error. Tests share and must re-seed the global; the stale doc misleads readers about how many slots exist.
- **Refactor direction**: Drop the dynamic registry: with one slot whose source (`crate::cron::settings::CronSettings`) lives in the same crate, call it directly from `settings`/`set_setting`/`unset_setting`, or pass the slot sources explicitly as a parameter built at the composition root. Remove `register_slot` from `cli::registry` and the three tests; fix the module doc.
- **Severity & priority**: Low · priority 40 · confidence 0.8
- **Status**: fixed

### `r4-arch-api-5` — Authorization rules for merge slots scattered inside CLI handlers

- **Category**: Architecture coherence
- **Pattern**: Authorization rules for merge slots scattered inside CLI handlers
- **Location**: crates/overlord/src/cli/merge.rs: own_ticket l.58-75, own_slot l.111-120, main-or-orchestrator predicate l.1186-1187 and l.1435-1436, is_main l.559, main checks l.1649, l.1761
- **Evidence**: Who may touch a slot is decided in the CLI handler file: own_ticket and own_slot are two near-identical 'caller == main_name || caller == owner' predicates; the 'main or orchestrator' rule is inlined twice (`orchestrator_name(db,key)?.as_deref() == Some(caller)` + `caller != main_name(db,key)?` at 1186-1187, again at 1435-1436), while merge/slots/calls.rs already owns `require_orchestrator`. Round-1 arch-orch-5 was fixed only for cli/review.rs; cli/merge.rs is now free.
- **Verification**: The main-or-orchestrator rule is inlined at cli/merge.rs:1186-1187 and 1435-1436, and ownership checks own_ticket (58-75) and own_slot (111-125) sit in the CLI handler, while merge::slots owns require_orchestrator. own_ticket and own_slot are less alike than claimed: one resolves the ticket session, the other the slot session. Extracting predicates into merge::slots while keeping each refusal text is behaviour-preserving.
- **Impact**: The next role or ownership rule for merge slots has to be found and changed at 4+ sites in a 1836-line handler file, outside the merge module that owns the slot state machine.
- **Refactor direction**: Add `may_touch_slot(db, key, caller, owner)` and `require_main_or_orchestrator(db, key, caller, does)` to merge::slots next to require_orchestrator; have own_ticket/own_slot and the two inline sites call them with their existing refusal texts.
- **Severity & priority**: Low · priority 35 · confidence 0.75
- **Status**: declined: behaviour change

### `r4-arch-web-3` — Sign-out / reload lifecycle of client-held state is scattered over three layers and two draft modules

- **Category**: Architecture coherence
- **Pattern**: Sign-out / reload lifecycle of client-held state is scattered over three layers and two draft modules
- **Location**: web/src/features/shell/Footer.tsx:87-96 (signOut); web/src/pwa.ts:15,133,191 (composerDrafts.unkept / carry + carryAskDrafts); web/src/main.tsx:15,58-59 (composerDrafts.restoreCarried, restoreAskDrafts); web/src/features/chat/drafts.ts:5; packages/core/src/asks/drafts.ts:10-80
- **Evidence**: composerDrafts (a store singleton declared inside features/chat/drafts.ts) is imported by shell/Footer.tsx:45, pwa.ts:15, main.tsx:15 and test/setup.ts:7, i.e. app bootstrap and the PWA updater depend on a chat feature file. Ask drafts are a separate module-global Map in packages/core/src/asks/drafts.ts with its own clearDrafts/carryAskDrafts/restoreAskDrafts. The rule 'what survives a reload / what dies on sign-out' is therefore coded three times by hand: Footer.signOut calls clearDrafts() then composerDrafts.clearAll(); pwa.ts:191 calls composerDrafts.carry(tabStore) && carryAskDrafts(tabStore); main.tsx:58-59 calls composerDrafts.restoreCarried(tabStore) and restoreAskDrafts(tabStore). Adding a third store (transcriptDepths already exists as a similar visit store, features/chat/transcriptDepths.ts, cleared only in test/setup.ts:38) means finding and editing all three call sites with no compiler help.
- **Verification**: There are two draft stores. Each is handled by hand in Footer.tsx:90-91 (clear), pwa.ts:191 (carry) and main.tsx:58-59 (restore), and the app root imports features/chat/drafts.ts. Both stores are covered today, so nothing leaks at present: this is a maintenance hazard, not a privacy bug. Gathering them into one lifecycle module preserves behaviour, provided the call order is kept: ask drafts before composer drafts on clear, composer drafts first on carry and restore.
- **Impact**: A new piece of owner-typed state can leak across sign-out (privacy) or be dropped on update reload with no single place that enumerates it; app-level files depend on feature internals (src root -> features/chat).
- **Refactor direction**: Add one module (e.g. web/src/lib/visitState.ts) that owns a list of {clear, carry, restore} entries for composerDrafts and the ask drafts and exposes clearOnSignOut(), carryAcrossReload(), restoreAfterReload(); Footer, pwa.ts and main.tsx call those three functions and no longer import features/chat/drafts.
- **Severity & priority**: Low · priority 35 · confidence 0.75
- **Status**: fixed

### `r4-arch-web-4` — Upward dependency: generic table utilities know the dock's internals

- **Category**: Architecture coherence
- **Pattern**: Upward dependency: generic table utilities know the dock's internals
- **Location**: web/src/features/table/panelParts.tsx:8,42-54 (usePanelFocus)
- **Evidence**: features/table is a utility feature imported by 9 others (inbox 9 imports, processes 3, roles 3, sessions 3, schedules 2, browser, chat, memory). usePanelFocus imports useDockLayoutOrNull from features/dock/DockProvider and decides focus behaviour from dock.mode === 'sheet' && !dock.visible and from a DOM query at.closest('[data-dock]') (line 51), a selector owned by the dock's markup. The dock in turn hosts tabs whose pages use table, closing a table <-> dock loop through InboxPage/TicketsPage -> dock/tabs/ItemSlot.
- **Verification**: usePanelFocus in panelParts.tsx:42-52 calls useDockLayoutOrNull and queries at.closest('[data-dock]'), which couples the table utility to the dock's markup. Its only callers are InboxPage.tsx:151 and TicketsPage.tsx:77, both free. Passing a sheetShut boolean computed by those callers preserves behaviour; panelParts.test.tsx needs a signature update, not a deletion.
- **Impact**: A change to how the dock marks or hides its sheet breaks panel focus in every table page with no type error; the table layer cannot be reused or tested without a dock provider.
- **Refactor direction**: Have usePanelFocus take an `obscured: boolean` (or a `holdsFocus` predicate) argument, and let the two page callers (InboxPage, TicketsPage), which already know the dock, compute it from a dock-owned helper such as `dockHidesPanel(layout)`; drop the import and the [data-dock] selector from table/.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `r4-clarity-api-3` — Inconsistent terminology: Entry.session is a session file path while `session` everywhere around it is the session's name

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: Entry.session is a session file path while `session` everywhere around it is the session's name
- **Location**: crates/overlord/src/rpc/supervisor/mod.rs:263-304 (struct Entry, field session), :720-727 (stop_unrecorded), :1180-1185 (record_session)
- **Evidence**: State.entries is keyed by session name, and every method takes `session: &str` as the name. Entry.session (undocumented, line 272) is set from the child's `sessionFile` (mod.rs:1181-1185, child.rs:741). At mod.rs:726, `.map(|(session, e)| (session.clone(), e.spec.env.clone(), e.session.clone()))` uses both meanings in one expression, and the next line rebinds the second one as `file`. record_session has to name its local `session_file` to compare it with `entry.session` (1181-1182).
- **Verification**: Entry.session (rpc/supervisor/mod.rs:272, undocumented) holds the sessionFile (mod.rs:1181-1185, child.rs:741) while entries are keyed by session name; mod.rs:726 maps `(session, e)` to `e.session` and rebinds it as `file`. resumable() at :318 also reads it as 'a session file'. Mechanical rename to session_file is behaviour-preserving.
- **Impact**: Readers have to work out which `session` is a name and which is a path in each expression of the supervisor's core (2141 + 1330 lines), and a swapped argument has the same String type.
- **Refactor direction**: Rename Entry.session to `session_file` (and the matching StoredSession/status reply fields inside rpc/supervisor if they carry the same meaning), and document it. This is a mechanical rename that keeps behaviour.
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: fixed

### `r4-clarity-api-6` — Misleading names: inverted-sense boolean predicates in the push gate (r3-clarity-api-1, still present; guard files now free)

- **Category**: Code clarity
- **Pattern**: Misleading names: inverted-sense boolean predicates in the push gate (r3-clarity-api-1, still present; guard files now free)
- **Location**: crates/overlord/src/guard/host.rs:529-545 (Probe impl protected_push, renumber_push, record_protected_push); guard/node_exec.rs:181,206; trait in crates/overlord-core/src/guard/mod.rs:259-272; consumers overlord-core/src/guard/rules/git.rs:1126,1216
- **Evidence**: `protected_push(repo, branch) -> Result<bool>` returns true when the push MAY run. git.rs:1216 refuses on `!ctx.probe.protected_push(..)?`, and git.rs:1126 does the same for `renumber_push`. `record_protected_push` and mod.rs:569 use 'protected push' as a noun for pushes already allowed. None of these files is in held4.tsv.
- **Verification**: Probe::protected_push/renumber_push (overlord-core guard/mod.rs:257-272) return true when the push MAY run, as their docs state; git.rs:1126 and :1216 refuse on `!probe.…(..)?`, HostProbe implements them at guard/host.rs:529-539. Current call sites are correct, so no bug; the predicate name reads as a classification and invites inversion. Rename across trait, HostProbe, node_exec and fakes is behaviour-preserving.
- **Impact**: This is a security gate whose predicate reads as 'is this a protected push'. A new rule that writes `if probe.protected_push(..) { refuse }` inverts authorisation and still compiles.
- **Refactor direction**: Rename the predicates to `may_push_protected` / `may_push_for_renumber` in the Probe trait, HostProbe, NodeExec probe and the fakes. Keep `record_protected_push` as the noun.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: deferred: R4FixCore

### `r4-clarity-daemon-2` — Misleading name

- **Category**: Code clarity
- **Pattern**: Misleading name
- **Location**: crates/overlord/src/daemon/boot.rs:21-22 SNAPSHOT_SECONDS (uses at 205, 261, 304-305, 319; daemon/events.rs:6)
- **Evidence**: `pub const SNAPSHOT_SECONDS: Duration = Duration::from_secs(60);` documented as 'The wait between two rounds of passes once restored'. It is a Duration (not seconds) and governs the whole round of every pass, not the Snapshot pass (PassName::Snapshot is one of 24 passes).
- **Verification**: boot.rs:21-22 declares `SNAPSHOT_SECONDS: Duration` as the wait between full rounds of all 24 passes. It is used at boot.rs:205,261,304-305,319 and events.rs:6, and swarm/snapshot.rs:3 refers to it too. The 'SECONDS' suffix on a Duration and the 'snapshot' word, which names only one pass, both mislead. A rename touches only internal code and tests (tests/daemon_loops.rs).
- **Impact**: The unit suffix and the 'snapshot' word both mislead: readers look for a snapshot cadence or treat it as a number of seconds.
- **Refactor direction**: Rename to ROUND_INTERVAL (or FULL_ROUND_EVERY) alongside RESTORE_RETRY/PARTIAL_GAP; update the doc line that names the TS constant.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `r4-clarity-daemon-4` — Magic strings duplicated / order encoded positionally in a 172-line builder

- **Category**: Code clarity
- **Pattern**: Magic strings duplicated / order encoded positionally in a 172-line builder
- **Location**: crates/overlord/src/config/settings.rs:236-408 settings()
- **Evidence**: 172-line function assembling the settings list by `rows.insert(position_of(...))` and ~60 `rows.push(...)` calls whose order is the UI order. Mixed id references: most via constants (crate::config::daemon::VERB_TIMEOUT, ...) but literals `"capacity.job-consumers"`, `"processes.enabled"` (lines 278-279) and `"backup.target"`, `"backup.workspace"`, `"backup.recipient"`, `"backup.identity"` (343-346) repeat the ids declared as literals in config/daemon.rs:423,446,840,863,886,911 (and daemon/mod.rs:845).
- **Verification**: settings.rs:278-279 and 343-346 use the literal ids 'capacity.job-consumers', 'processes.enabled' and 'backup.*', which config/daemon.rs:423,446,840,863,886,911 and daemon/mod.rs:845 also declare as literals; the neighbouring rows use consts. The function is long but linear (insert/push), not cyclomatically complex, and tests/config_settings.rs exercises these ids. That makes it duplicated literals rather than duplicated logic, so low. Introducing consts is behaviour-preserving. Restructuring the order into per-section lists is feasible, but the row order must be kept exactly.
- **Impact**: A renamed id in config/daemon.rs silently breaks settings() only at runtime (`daemon()` returns Error::internal 'no daemon setting'); the section order is only readable by simulating the inserts.
- **Refactor direction**: Declare consts for the six literal ids in config/daemon.rs and use them in both places; express the order as a static per-section list of ids (stored vs daemon) iterated once, instead of interleaved insert/push.
- **Severity & priority**: Low · priority 35 · confidence 0.75
- **Status**: fixed

### `r4-clarity-node-3` — Inconsistent terminology: one verb `take` for five unrelated operations

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: one verb `take` for five unrelated operations
- **Location**: crates/overlord/src/node/link.rs:102 Taken::take, node/link.rs:1123 Links::take, node/move.rs:526 take, node/mesh_relay.rs:359 take, node/transfer.rs:49 take, node/uplink.rs:678 take
- **Evidence**: Taken::take = dedupe a frame seq (returns Took::Again/TooFarAhead); Links::take = decode and dispatch one websocket message (326 lines); move::take = stop a session and copy its transcript off a holder; mesh_relay::take = route an inbound body to its waiter; transfer::take = start a transcript transfer; uplink::take = node-side frame decode. Two of them live in the same file (link.rs) with different receivers.
- **Verification**: `take` names six unrelated operations: link.rs:102 (seq dedupe), link.rs:1123 (message decode/dispatch), move.rs:526, mesh_relay.rs:359, transfer.rs:49, uplink.rs:678. This is naming friction, which the rubric rates Low, not Medium. Private/crate-internal renames are behaviour-preserving (pub ones need caller updates only).
- **Impact**: Searching or reading `take(` never tells which concept is meant; in link.rs the frame-dispatch `take` calls the seq-dedupe `take`, so call sites read as recursion.
- **Refactor direction**: Rename by meaning: Taken::admit_seq, Links::handle_message / uplink::handle_message, move::stop_and_copy_transcript, mesh_relay::deliver, transfer::start.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `r4-clarity-orch-8` — Magic numbers and strings in logic

- **Category**: Code clarity
- **Pattern**: Magic numbers and strings in logic
- **Location**: crates/overlord/src/swarm/dispatch.rs:595 `slice_utf16(d.body, 500)`; swarm/fallback.rs:205 `slice_utf16(.., 200)`; swarm/status.rs:328 `recent_runs(db, key, 10)`; swarm/build_cache.rs:154 `m.blocks() * 512`; merge/ladder.rs:62,84,174 and swarm/merge ladder levels `"ask-every-time"`, `"ask-until-revoked"`, `"ask-once"`
- **Evidence**: Literals 500/200/10/512 sit inline in expressions with no name (the only hint for 512 is the unit of st_blocks, not stated); ladder.rs matches level strings by literal in stance(), spent_by_use() and the yes-keeping branch even though LADDER_LEVELS exists, and the same three literals are re-typed in merge/admin_grants.rs:527 and push_grants.rs tests.
- **Verification**: The literals the reviewer cites are present: dispatch.rs:595 (500), fallback.rs:205 (200), status.rs:328 (10) and build_cache.rs:154 (512). ladder.rs re-types the ask level strings in stance() (line 62), spent_by_use() (line 84) and expiry() (line 174), although LADDER_LEVELS (config/stored.rs:182) already lists them. Tests cover the levels (ladder.rs:203-212), so a typo would most likely be caught; the impact is comprehension only. Naming constants changes no output.
- **Impact**: Changing the brief-excerpt length or a ladder level name needs a grep; a typo in a level literal silently falls to `Refuse`.
- **Refactor direction**: Name the constants (`BRIEF_EXCERPT_UTF16`, `FALLBACK_MESSAGE_UTF16`, `RECENT_RUNS_LISTED`, `ST_BLOCKS_UNIT`) and define the three ask levels once next to LADDER_LEVELS, used by stance/spent_by_use.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: partly fixed: the ladder level literals are in merge/ (not this package)

### `r4-clarity-web-7` — Same constant name, different meaning

- **Category**: Code clarity
- **Pattern**: Same constant name, different meaning
- **Location**: web/src/features/artifacts/EndReviewButton.tsx:5 (ARMED_MS = 4000) vs web/src/features/chat/Queued.tsx:297 (ARMED_MS = 2_000); SETTLE_MS in features/artifacts/kit/bridgeCore.ts:32 (250) vs routes/__root.tsx:13 (3_000)
- **Evidence**: Two ARMED_MS with 4 s and 2 s and two SETTLE_MS with 250 ms and 3 s, all grep-identical names; the first ARMED_MS is exported.
- **Verification**: ARMED_MS is 4000 in EndReviewButton.tsx:5 (exported, used by its test) and 2_000 in Queued.tsx:297. SETTLE_MS is 250 in bridgeCore.ts:32 and 3_000 in routes/__root.tsx:13, while @overlord/core/announce exports yet another SETTLE_MS used by SettingsPage and Search. Renaming changes no values; EndReviewButton.test.tsx must follow the rename, which is an update, not a deletion.
- **Impact**: Searching one name returns unrelated timings; a future shared import risks wrong value.
- **Refactor direction**: Name each for what it arms/settles (e.g. END_REVIEW_CONFIRM_MS, QUEUE_CLEAR_CONFIRM_MS, BRIDGE_SCROLL_SETTLE_MS, SERVER_RESTART_SETTLE_MS), or share one confirm-arm constant if the intent is the same.
- **Severity & priority**: Low · priority 35 · confidence 0.95
- **Status**: fixed

### `r4-dead-api-1` — Production pub function reached only by tests (ungated)

- **Category**: Dead code and unused artifacts
- **Pattern**: Production pub function reached only by tests (ungated)
- **Location**: crates/overlord/src/cli/access.rs of_vigie (l.241-251)
- **Evidence**: rg -w of_vigie over crates/ finds the definition (l.243), its own inline test module (l.362-393, after #[cfg(test)]) and src/tests/vigie_verbs.rs:256. No production code calls it: Vigie verbs are matched through crate::vigie::verbs::forwarded/FORWARDED and access_of, never by parsing Vigie's access word. The fn is ungated `pub` in a `pub mod cli` (lib.rs:19), so rustc's dead_code lint cannot flag it.
- **Verification**: rg -w of_vigie over crates/ finds only the definition (crates/overlord/src/cli/access.rs:243), its inline test module (access.rs:362,387-393) and the in-crate test src/tests/vigie_verbs.rs:256. No production path calls it, so it is an unused production item. Gating it with #[cfg(test)] keeps both test users compiling (src/tests is in-crate test code) and changes no behaviour.
- **Impact**: Reads as a production translation of Vigie's access classes (including the legacy `loup` alias) that nothing in the daemon applies; a reader can believe Vigie's `access` field is honoured at runtime when only a consistency test reads it.
- **Refactor direction**: Gate it with #[cfg(test)] (as round 3 did for encode_event_id and write_dismissed) or move it into the vigie_verbs test as a local helper; behaviour is unchanged.
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: fixed

### `r4-dead-api-2` — Production pub method reached only by its own unit test (ungated)

- **Category**: Dead code and unused artifacts
- **Pattern**: Production pub method reached only by its own unit test (ungated)
- **Location**: crates/overlord/src/isolation/users.rs UserDb::user_by_uid (l.93-95)
- **Evidence**: rg -w user_by_uid over crates/ finds only the definition (l.93) and one assert in the file's #[cfg(test)] mod tests (l.140, module starts l.113). Production lookups go through UserDb::user(name) (session.rs, spawner.rs, code_git.rs). The method is ungated `pub` in `pub mod users` (isolation/mod.rs:19) under `pub mod isolation` (lib.rs:32), so dead_code does not fire.
- **Verification**: UserDb::user_by_uid (crates/overlord/src/isolation/users.rs:93-95) is referenced only by the test assert at users.rs:140. Production code resolves users through UserDb::user(name). Removing the method with its assert, or gating it with #[cfg(test)], preserves behaviour.
- **Impact**: Single unused lookup compiled into production and kept alive only by a test assertion; suggests uid-based resolution is a supported path when no caller uses it.
- **Refactor direction**: Delete the method and its test assertion, or mark it #[cfg(test)] if the test value is wanted.
- **Severity & priority**: Low · priority 35 · confidence 0.95
- **Status**: fixed

### `r4-dead-daemon-1` — Unreferenced export (production fn reached only from tests)

- **Category**: Dead code and unused artifacts
- **Pattern**: Unreferenced export (production fn reached only from tests)
- **Location**: crates/overlord/src/pins.rs end_due (lines 1486-1497)
- **Evidence**: pub fn end_due is a one-line wrapper `end_due_with(db, key, now, reads, &TodoReads::new())`. rg -w end_due across crates/ web/src packages: the only non-comment callers are crates/overlord/src/tests/pins.rs:10,494. The production pass calls end_due_with directly (pins_pass.rs:16,108). Doc comments still route readers to it as the judge: pins.rs:8, pins.rs:376 ('A pin [`end_due`] ended'), pins.rs:751, pins.rs:1499, pins.rs:1532, and pins_pass.rs:1 ('as [`crate::pins::end_due`] judges').
- **Verification**: pins.rs:1490 end_due only calls end_due_with(..., &TodoReads::new()). Its only callers are tests/pins.rs:10,494; the production pass uses end_due_with. Doc links at pins.rs:8,376,751,1499,1532 and pins_pass.rs:1 point readers to the wrapper the daemon never runs. Moving it into the test module and re-pointing the links changes no behaviour.
- **Impact**: Readers following pins_pass.rs:1 and the pins.rs module doc land on a wrapper the daemon never runs. The real entry point is end_due_with, which also reads Vigie's to-dos (TodoReads), and that difference is hidden.
- **Refactor direction**: Delete end_due, or move it into the test module as a helper. Point the doc links at end_due_with, and have tests/pins.rs call end_due_with(…, &TodoReads::new()).
- **Severity & priority**: Low · priority 35 · confidence 0.92
- **Status**: fixed

### `r4-dead-node-3` — Production method used only by tests

- **Category**: Dead code and unused artifacts
- **Pattern**: Production method used only by tests
- **Location**: crates/overlord/src/browser/mux.rs: Mux::has_conn (l.1109-1112)
- **Evidence**: rg -w has_conn crates/ finds the definition and browser/mux_tests.rs:578 only.
- **Verification**: Mux::has_conn (browser/mux.rs:1109-1112) is referenced only at mux_tests.rs:578. Moving it into a #[cfg(test)] impl, or asserting via connections() (mux.rs:1101-1106), is behaviour-preserving.
- **Impact**: A pub method of the browser multiplexer is kept only for one assertion, so the production API looks bigger than it is.
- **Refactor direction**: Move it into a #[cfg(test)] impl block, or have the test assert on connections().0.contains(&a), which already exists (l.1101-1106).
- **Severity & priority**: Low · priority 35 · confidence 0.95
- **Status**: fixed

### `r4-dead-node-4` — Production wrapper used only by tests

- **Category**: Dead code and unused artifacts
- **Pattern**: Production wrapper used only by tests
- **Location**: crates/overlord/src/vault/scan.rs: added_hits (l.41-47)
- **Evidence**: rg -w added_hits crates/ finds the definition, a doc link (l.49) and the inline #[cfg(test)] module (l.215, 230) only. Production code calls added_hit_lines directly.
- **Verification**: vault/scan.rs:42 added_hits is used only by the inline test module (scan.rs:215,230) and a doc link at scan.rs:49; production goes through added_hit_lines. Gating it with #[cfg(test)] and rewording the scan.rs:49 doc changes no behaviour.
- **Impact**: A pub function exists only so tests can drop the line text. It reads like a scan entry point that no scanner uses.
- **Refactor direction**: Make it #[cfg(test)] or a helper in the tests module that maps added_hit_lines; point the l.49 doc at the function's own description.
- **Severity & priority**: Low · priority 35 · confidence 0.95
- **Status**: fixed

### `r4-dead-node-5` — Production constant used only by tests

- **Category**: Dead code and unused artifacts
- **Pattern**: Production constant used only by tests
- **Location**: crates/overlord/src/upgrade/advise.rs: NO_RESULT_SECONDS (l.55-60)
- **Evidence**: rg -w NO_RESULT_SECONDS crates/ finds only the definition, a comment (advise.rs:320) and tests/upgrade_cli.rs:15,605,608,614. Production reads the setting through config::daemon (UPGRADE_NO_RESULT, daemon.rs:1128) via the accessor below it.
- **Verification**: NO_RESULT_SECONDS (upgrade/advise.rs:60) is referenced only by tests/upgrade_cli.rs:15,605-614 and a comment at advise.rs:320; production reads no_result(env) (advise.rs:69). Its doc also has two overlapping summary lines (advise.rs:52-54). Moving it to the test and renaming the setting in the advise.rs:320 comment is behaviour-preserving; advise.rs is not off-limits (only release/run/signature are).
- **Impact**: A pub constant with its own clippy #[allow] looks like it is the live timeout, but production uses the configurable setting. This is the same pattern round 1 reported for release.rs POLL_SECONDS.
- **Refactor direction**: Move the f64 conversion into the test (or a #[cfg(test)] const) and change the advise.rs:320 comment to name the upgrade.no-result-seconds setting.
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: fixed

### `r4-dead-rustlib-2` — Production export reached only from tests

- **Category**: Dead code and unused artifacts
- **Pattern**: Production export reached only from tests
- **Location**: crates/overlord-core/src/github.rs branch_pr (l.501-519); doc link in url_pr (l.600)
- **Evidence**: `rg -n -w branch_pr crates` finds the definition at github.rs:502, the doc reference at github.rs:600 ('as [`branch_pr`] reads it') and 8 calls, all in crates/overlord-core/src/tests/github.rs (l.15, 94, 120, 132, 179, 217, 236, 256, 266). It has no production caller in crates/overlord or any other crate. The function is pub and not gated by #[cfg(test)].
- **Verification**: branch_pr is defined at crates/overlord-core/src/github.rs:502 and named in the url_pr doc comment at github.rs:600. Its only calls are in crates/overlord-core/src/tests/github.rs (lines 94-266). No production crate calls it. The tests should move onto url_pr, which shares PR_FIELDS and pull_request_of, and the doc comment should be reworded. Error text does not change: each function formats its own `what`, and this work only touches test code and an unused function. The fix is more work than the other two because tests have to move, not be deleted.
- **Impact**: The tests exercise a `gh pr list --head` path that the daemon never runs, so their coverage of PR reading says nothing about the live path (url_pr and gh_batch). url_pr's doc also defines its behaviour by pointing at this dead function.
- **Refactor direction**: Move the PR_FIELDS/pull_request_of parsing assertions onto url_pr (or the shared pull_request_of), then delete branch_pr and its tests. If the --head lookup is meant to stay as a test fixture, gate it with #[cfg(test)]. Reword url_pr's doc so it stands on its own. Behaviour does not change.
- **Severity & priority**: Low · priority 35 · confidence 0.93
- **Status**: fixed

### `r4-dead-web-1` — Exported UI primitives that only their own story uses (round-1 dead-web-1 left them behind in files that are otherwise used)

- **Category**: Dead code and unused artifacts
- **Pattern**: Exported UI primitives that only their own story uses (round-1 dead-web-1 left them behind in files that are otherwise used)
- **Location**: web/src/components/ui/progress.tsx ProgressLabel (l.46), ProgressValue (l.56), export l.66; web/src/components/ui/bubble.tsx BubbleGroup (l.7), BubbleReactions (l.103), export l.123; web/src/components/ui/alert.tsx AlertAction (l.63), export l.73; web/src/components/ui/kbd.tsx KbdGroup (l.16); web/src/components/ui/card.tsx CardAction (l.58), CardFooter (l.74), export l.87
- **Evidence**: rg -w over web/src, web/scripts, web/.storybook, packages/ and plugin-sdk/ finds each of the 8 components only in its defining file and its own *.stories.tsx (progress.stories.tsx:2,10-11; bubble.stories.tsx:2,56,64; alert.stories.tsx:3,59; kbd.stories.tsx:2,19; card.stories.tsx:8,22,29). No production file renders any of them. Round 1 (dead-web-1, fixed) deleted whole components/ui files for the same reason: only a story imported them.
- **Verification**: Grep over web/, packages/ and plugin-sdk/ finds ProgressLabel/ProgressValue (progress.tsx:46,56), BubbleGroup/BubbleReactions (bubble.tsx:7,103), AlertAction (alert.tsx:63), KbdGroup (kbd.tsx:16) and CardAction/CardFooter (card.tsx:58,74) only in their defining files and their own *.stories.tsx. None of the files is off-limits; the only off-limits ui file is sheet.tsx. Deleting the functions, their export entries and the story cases does not change app behaviour. This is dead code, not a BUG.
- **Impact**: Eight components (about 70 lines plus their story cases) are maintained, type-checked and documented in Storybook with no consumer, suggesting the app uses parts it does not.
- **Refactor direction**: Delete the eight functions, drop them from each file's export list and remove the story cases that show them; re-add from the shadcn registry (web/components.json) when a feature needs one.
- **Severity & priority**: Low · priority 35 · confidence 0.92
- **Status**: fixed

### `r4-design-api-3` — Duplicated logic (DRY): crate::locks::lock ("the crate's one way to take a std mutex") bypassed in CLI and guard host code

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): crate::locks::lock ("the crate's one way to take a std mutex") bypassed in CLI and guard host code
- **Location**: crates/overlord/src/cli/merge.rs lock (l.54-56); crates/overlord/src/cli/upgrade.rs lock (l.88-90); crates/overlord/src/cli/node.rs l.461, 465, 537, 569, 681; crates/overlord/src/guard/facts.rs l.71, 106, 159
- **Evidence**: locks.rs documents `pub fn lock<T>(mutex: &Mutex<T>)` as the crate's one way to take a std mutex, and cli/mod.rs Keyed::db already uses it. Yet cli/merge.rs and cli/upgrade.rs each redefine a private `fn lock(db: &Mutex<Db>)` with the identical body `db.lock().unwrap_or_else(PoisonError::into_inner)`, and cli/node.rs (5 sites) and guard/facts.rs (3 sites) inline the same expression. Round 3 (r3-design-api-1) fixed this in rpc/supervisor and isolation only; these files are now free.
- **Verification**: crate::locks::lock is the crate's shared poison-tolerant helper (locks.rs:6-7). The private duplicate helpers are at cli/merge.rs:54-56 and cli/upgrade.rs:88-90, and the same unwrap_or_else(PoisonError::into_inner) expression is inlined in cli/node.rs:461, 465, 537, 569, 681 and guard/facts.rs:71, 106, 159. None of these files is off-limits. This is a consistency issue with no failing path, so it stays low. Replacing the local helpers with crate::locks::lock and dropping the unused PoisonError imports is behaviour-preserving, since the helper bodies are identical.
- **Impact**: Three spellings of one poison policy in the slice; a change to the policy (e.g. logging poisoning) misses these 10 sites, and readers must check each private `lock` to know it matches the shared one.
- **Refactor direction**: Delete the two private `fn lock` helpers and replace them and the 8 inline `.lock().unwrap_or_else(PoisonError::into_inner)` calls with `crate::locks::lock(&m)`; drop the then-unused PoisonError imports.
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: fixed

### `r4-design-daemon-4` — Duplicated logic (DRY): poison-tolerant locking still inlined instead of crate::locks::lock

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): poison-tolerant locking still inlined instead of crate::locks::lock
- **Location**: crates/overlord/src/ci_main/pass.rs:156-158 fn lock; crates/overlord/src/plugins/github.rs:55,75; crates/overlord/src/config/daemon.rs:244 write_key
- **Evidence**: ci_main/pass.rs keeps a private `fn lock(db: &Mutex<Db>)` whose body is `db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)`, identical to locks.rs:6-8 ('The crate's one way to take a std mutex'). plugins/github.rs:55 and :75 and config/daemon.rs:244 (now free) write the same expression inline on Mutex values.
- **Verification**: ci_main/pass.rs:156-158 private lock is identical to locks.rs:6-8; plugins/github.rs:55,75 and config/daemon.rs:244 inline the same expression. The finding understates scope: cli/merge.rs:54, merge/attach.rs:32, mimic/node_keys.rs:21, github_app/mod.rs:369, cli/upgrade.rs:88 keep the same private fn (api/mod.rs:240 is off-limits). Replacement with crate::locks::lock is mechanical and behaviour-identical.
- **Impact**: The poison policy stays stated in several places, the drift rounds 2 and 3 removed elsewhere in the slice.
- **Refactor direction**: Replace the three inline uses with crate::locks::lock(&m) and delete ci_main/pass.rs fn lock in favour of the shared one. (RwLock uses in config/settings.rs and telemetry/otel.rs have no shared helper and are out of scope.)
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: partly fixed: ci_main/pass.rs is held (ci-main-restart-pending-lost); the other private `fn lock` copies are in other packages' files

### `r4-design-node-4` — Duplicated logic (DRY) with drift: hand-rolled temp-file-and-rename instead of crate::atomic_file::write

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: hand-rolled temp-file-and-rename instead of crate::atomic_file::write
- **Location**: crates/overlord/src/node/follow.rs write_marker (l.158-163); crates/overlord/src/upgrade/core_job.rs plist write (l.101-104)
- **Evidence**: Both write to a fixed sibling (`<file>.json.tmp`, `<plist>.tmp`) with std::fs::write then std::fs::rename. crate::atomic_file::write is documented as 'The crate's one whole-file write' and adds what these lack: a per-process unique temp name (two writers never share one) and removal of the temp file on failure.
- **Verification**: node/follow.rs:158-163 (write_marker) and upgrade/core_job.rs:101-104 (the plist swap) each write a fixed sibling .tmp and rename it, with no cleanup on failure. crate::atomic_file::write (atomic_file.rs:27-34) adds a per-process unique temp name and removes the temp on failure. Both call sites create the temp with default permissions, so atomic_file::write(path, bytes, None) keeps the same result and the same error mapping.
- **Impact**: A failed write leaves a stale .tmp beside the marker/plist, and two concurrent writers of the same target race on one temp path; the shared helper already handles both.
- **Refactor direction**: Call crate::atomic_file::write(path, bytes, None) in write_marker and in the plist swap (mapping the io::Error as today).
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `r4-react-core-2` — RC-14: ref.current read during render and passed down as a prop

- **Category**: react-core
- **Pattern**: RC-14: ref.current read during render and passed down as a prop
- **Location**: web/src/features/chat/navigator/Navigator.tsx Navigator, line 283 (`log={log.current}` on <Minimap>)
- **Evidence**: Navigator's JSX passes `log={log.current}` to Minimap during render. A ref change does not schedule a render, so Minimap gets whatever element the ref held at the parent's last render. On the render before the log element is attached, that value is null. With the compiler on, reading a ref in render is a `refs` diagnostic, so the component is not compiled.
- **Verification**: Navigator.tsx:283 passes log={log.current} during render, which is a compiler refs violation. The claimed stale or null prop is largely moot: Minimap renders only when shown (measured && sections, l.228-257), and measured needs useLogLayout(log) to have measured the attached element, which re-renders Navigator. The log element is also stable. That leaves a compiler bailout and an idiom issue, so low. Passing the ref object, or keeping the element in state through a callback ref, and reading it in Minimap's effect and handlers (Minimap.tsx:327-396) is feasible.
- **Impact**: Minimap's `log` prop can be stale or null until an unrelated state change re-renders Navigator. Navigator also loses compiler memoisation, in the chat view's hottest component.
- **Refactor direction**: Pass the ref object (`log={log}`) and read `.current` inside Minimap's effects and handlers. Or keep the element in state through a callback ref (`const [logEl, setLogEl] = useState<HTMLElement|null>(null)`) so attaching it triggers a render.
- **Severity & priority**: Low · priority 35 · confidence 0.75
- **Status**: fixed

### `r4-state-api-1` — Mutable globals chained by call order: process-wide OnceLocks whose parameterised initialiser ignores its arguments after the first caller (re-report of r3-state-api-1; isolation/, cli/credential.rs and vault/run.rs are no longer off-limits)

- **Category**: State management
- **Pattern**: Mutable globals chained by call order: process-wide OnceLocks whose parameterised initialiser ignores its arguments after the first caller (re-report of r3-state-api-1; isolation/, cli/credential.rs and vault/run.rs are no longer off-limits)
- **Location**: crates/overlord/src/isolation/mod.rs: static DAEMON (l.48), daemon_isolation (l.51-56), daemon_spawner (l.59-62), credential_run_as (l.66-84), hosting_parts (l.87+); crates/overlord/src/isolation/session.rs: static SPAWNER (l.28) and spawner_ready; callers cli/credential.rs:512, rpc/hosting.rs:97, vault/run.rs:195
- **Evidence**: DAEMON is filled by `DAEMON.get_or_init(|| session::Isolation::for_daemon(env, overlord_exe))` (mod.rs:52-55). Whichever runs first, hosting_parts (rpc/hosting.rs:97) or credential_run_as (cli/credential.rs:512, which itself calls daemon_isolation(env, &overlord_exe(env)) at mod.rs:73), builds it from its own env; every later caller's env/overlord_exe is silently ignored. daemon_spawner() takes no parameter and returns None until one of them has run; vault/run.rs:195 start_as depends on that order. SPAWNER (session.rs:28) is set as a side effect of boot() and read through a no-parameter accessor inside Isolation::for_daemon.
- **Verification**: DAEMON is filled by get_or_init in daemon_isolation (isolation/mod.rs:52-55), so later env/overlord_exe arguments to hosting_parts (rpc/hosting.rs:96-97) and credential_run_as (mod.rs:73, called from cli/credential.rs:512) are ignored; daemon_spawner (mod.rs:60) and the SPAWNER accessor (session.rs:28,116-123) are hidden order-dependent globals. Not a BUG: every caller runs in overlordd with the same process Env and overlord_exe(env), and vault/run.rs:195 is reached only after credential_run_as returned Some, which already filled DAEMON. Pure hidden-state/testability friction (tests can build Isolation::for_daemon directly), so medium is overstated; threading one Option<Arc<Isolation>> from the daemon composition root is behaviour-preserving and touches no off-limits file.
- **Impact**: Whether sessions run isolated and whether with_credentials can run as a session user depends on three process globals and on which subsystem touched them first, not on the arguments passed. hosting_parts(env, exe)'s signature hides that env is ignored after the first call, and tests in one binary cannot get different isolation configs (shared OnceLock).
- **Refactor direction**: Build the Option<Arc<Isolation>> once at the daemon composition root (next to the spawner start, passing the spawner's start result as a value) and hand it explicitly to HostingOptions::for_daemon, the credential verb context and vault::run::start_as; delete DAEMON, daemon_isolation, daemon_spawner and the SPAWNER accessor. Tests construct their own Isolation or none.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: deferred: own ticket

### `r4-state-daemon-2` — Process-wide write locks duplicated per file and held by caller convention

- **Category**: State management
- **Pattern**: Process-wide write locks duplicated per file and held by caller convention
- **Location**: crates/overlord/src/models_file.rs: static WRITE / writing() (l.89-93) used by mimic/models_yml.rs:105; crates/overlord/src/config/daemon.rs: DaemonFile::write_key static WRITING (l.242-245); crates/overlord/src/skill_sources.rs: static DISABLED_WRITE (l.48) / update_disabled; (same idiom in api/dismissals.rs:19, api slice)
- **Evidence**: Four separate `static Mutex<()>` globals each serialise one read-modify-write of a file. `models_file::writing()` hands out the guard separately from `commit()` (l.96), so correctness depends on each writer remembering to take the guard before reading (the doc at l.88 states 'Held by each writer ... from its read to its rename'); `commit` itself takes no lock. `config/daemon.rs` locks with a raw `WRITING.lock().unwrap_or_else(PoisonError::into_inner)` rather than `crate::locks::lock`.
- **Verification**: Separate static mutexes guard separate read-modify-writes: models_file.rs:89-93 (writing(), separate from commit at l.96), config/daemon.rs:243-244 (raw .lock().unwrap_or_else), skill_sources.rs:48/55 and api/dismissals.rs:19. commit has a single caller (mimic/models_yml.rs:105/124), and that caller takes the guard, so the lost-write risk is hypothetical. Each site is a few repeated lines, so low. A shared per-path update helper is feasible without touching off-limits files.
- **Impact**: Each new read-modify-write file reinvents the lock; a new writer of models.yml that calls `commit` without `writing()` loses concurrent writes silently, and nothing in the signature warns it.
- **Refactor direction**: Provide one `atomic_file::update(path, |current: Option<&str>| -> Option<String>)` that takes a per-path lock (e.g. a static map keyed by path) around read + atomic write, and route models_yml, DaemonFile::write_key, update_disabled and dismissals through it; remove the four statics and the public `writing()` guard.
- **Severity & priority**: Low · priority 35 · confidence 0.75
- **Status**: partly fixed: the cross-file `atomic_file::update` was not built (declined: behaviour change risk)

### `r4-arch-node-5` — Circular dependency (node <-> vault) with the wire codec in the central module

- **Category**: Architecture coherence
- **Pattern**: Circular dependency (node <-> vault) with the wire codec in the central module
- **Location**: crates/overlord/src/vault/mod.rs: resolved_of (l.28-45), value_of (l.47-~60); crates/overlord/src/vault/route.rs:8 (use crate::node::link::LiveNode); crates/overlord/src/node/node_vault/{bitwarden.rs:17,onepassword.rs:14}; node/link.rs:56,720
- **Evidence**: crate::vault is documented as 'The central's end of vault grants' (vault/mod.rs:1), yet the node daemon's providers import crate::vault::resolved_of to encode a ResolvedRef (bitwarden.rs:349, onepassword.rs:369), whose decoder value_of sits beside it. vault/route.rs depends on node::link::LiveNode (capable_of, choose_node), and node/link.rs depends on vault::{CentralGrant, CentralVault} and vault::route::capable_of: node -> vault -> node.
- **Verification**: vault/mod.rs:1 calls the module the central's end, yet node_vault/bitwarden.rs:17 and onepassword.rs:14 import crate::vault::resolved_of (decoder value_of at vault/mod.rs:47); vault/route.rs:8 uses node::link::LiveNode while node/link.rs:56,720 uses vault::{CentralGrant,CentralVault} and vault::route::capable_of. Moving the codec beside ResolvedRef in overlord-node-proto and decoupling route from LiveNode is behaviour-preserving.
- **Impact**: The node side of the vault links the central's vault module; the encode/decode pair of a proto type lives away from the type (overlord_node_proto::vault::ResolvedRef), so a change to the wire form touches the central module and both node providers.
- **Refactor direction**: Move resolved_of/value_of next to ResolvedRef in overlord-node-proto/src/vault (as ResolvedRef::of_bytes / into_value). Have route::capable_of/choose_node take the advertised capabilities (or a small trait/struct with id, name, online, capabilities) instead of node::link::LiveNode.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: declined: crosses crates

### `r4-arch-node-8` — Misplaced ownership (browser secret owned by the API module)

- **Category**: Architecture coherence
- **Pattern**: Misplaced ownership (browser secret owned by the API module)
- **Location**: crates/overlord/src/api/token.rs:46 ensure_browser_key; crates/overlord/src/browser/mod.rs:17,178; crates/overlord/src/browser/http.rs:23,180
- **Evidence**: ensure_browser_key is defined in api::token but rg finds its only callers in browser/mod.rs and browser/http.rs; the API never uses the browser key. browser therefore imports crate::api, the HTTP layer, for its own secret.
- **Verification**: ensure_browser_key is defined in crates/overlord/src/api/token.rs:46 as a one-line wrapper over the private ensure_secret (token.rs:14). rg shows its only callers are crates/overlord/src/browser/mod.rs:17,178 and crates/overlord/src/browser/http.rs:23,180. Those two lines are the browser module's only imports from crate::api, and the module doc at token.rs:1-2 covers only the API bearer token and the enroll password. Moving the wrapper, plus ensure_secret, to a neutral module or into browser changes no output, error text or order, and touches no off-limits file. This is a refactor, not a behaviour bug.
- **Impact**: The browser subsystem depends on the API module for a file it alone reads; changes to api/token.rs (API bearer and enroll tokens) and the browser's key are coupled.
- **Refactor direction**: Move ensure_browser_key into browser (it is a one-line call to a shared ensure_secret helper, which can move to a neutral module such as crate::atomic_file or overlord_core::state) and drop browser's import of crate::api.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed (already in tree)

### `r4-arch-rustlib-2` — Split ownership of GitHub identity across crates: core::github keeps its account-token logic private and the daemon re-implements it (residual of round-1 arch-rustlib-4; github.rs now free)

- **Category**: Architecture coherence
- **Pattern**: Split ownership of GitHub identity across crates: core::github keeps its account-token logic private and the daemon re-implements it (residual of round-1 arch-rustlib-4; github.rs now free)
- **Location**: crates/overlord-core/src/github.rs: gh_token (pub(crate), l.66-71), other_logins/gh_read (l.461-495), url_pr (l.601-610); duplicate in crates/overlord/src/github_app/daemon.rs: account_auth (l.85-95), used by crates/overlord/src/github_broker.rs AccountTokenSource (l.54-80); crates/overlord/src/plugins/github.rs active_token (l.132-145)
- **Evidence**: core::github::gh_token runs `gh auth token -u <account>`, js_trims stdout and accepts it when code==0 and the result is non-empty. github_app::daemon::account_auth runs the same Call::new(["gh","auth","token","-u",account]) with the same js_trim/code==0/non-empty test. It differs only in returning an Error instead of None. Core's gh_read also has its own identity policy (the active account, then each other working login's GH_TOKEN), while the daemon's DaemonGithub::url_pr (daemon.rs:202-215) picks between its own GitHub App auth (url_pr_with) and core's url_pr fallback. So deciding which identity reads GitHub happens in two crates. plugins/github.rs has a third `gh auth token` reader for the active account.
- **Verification**: The account-token reader in core github.rs:66-71 (gh_token) and github_app/daemon.rs:85-95 (account_auth) run the same call `gh auth token -u <account>` with the same js_trim, code==0 and non-empty checks; only the return type differs. plugins/github.rs:132-145 reads a different token, the active account's with no -u, so it is not a third copy. The duplicated logic is about 4 lines. The policy split is real: core gh_read (l.461-495) falls back across accounts, while DaemonGithub::url_pr (daemon.rs:202-215) chooses App or core. Its maintenance cost is small, so this is downgraded to Low. A safe fix is a pub core reader returning Result with account_auth's error text, which account_auth wraps.
- **Impact**: A change to how an account token is read (a host flag, error wording, caching) must be made in two or three places. Core's account-fallback policy also sits below a daemon layer that already owns GitHub identity, so the two policies can drift.
- **Refactor direction**: Make one token reader the single source: expose core's gh_token as a pub fn returning Result (the account_auth error wording), and have github_app::daemon::account_auth wrap it into GhAuth. Or move the account-fallback read (gh_read, other_logins, gh_token) into github_app::daemon, next to DaemonGithub, so core::github only parses repos, rollups and PR JSON.
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: fixed

### `r4-clarity-api-4` — Cryptic names: Entry.failing vs Entry.failed, two undocumented-vs-documented Option<String> reasons one letter apart

- **Category**: Code clarity
- **Pattern**: Cryptic names: Entry.failing vs Entry.failed, two undocumented-vs-documented Option<String> reasons one letter apart
- **Location**: crates/overlord/src/rpc/supervisor/mod.rs:280-283 (Entry.failing, failed); child.rs:686, 1227-1229; mod.rs:1958-1964
- **Evidence**: `failing: Option<String>` has no doc. It holds the error of a start that failed after the child was spawned (child.rs:686), and the exit handler consumes it (child.rs:1227 `start failed: {failing}`). `failed: Option<String>` is the 'gave up after RESTART_CAP' reason (mod.rs:1964). `stopping: bool` (279) sits beside `Nap::Stopping`, which is a different state (child.rs:1220-1222 tests both).
- **Verification**: Entry.failing (mod.rs:280, undocumented) is set at child.rs:686 and consumed at child.rs:1227 as `start failed: {failing}`; Entry.failed (mod.rs:283) is the RESTART_CAP give-up reason set at mod.rs:1964. `stopping` (mod.rs:279, undocumented) sits beside Nap::Stopping, both tested at child.rs:1218-1222. Naming friction only; rename/doc is safe.
- **Impact**: Two near-identical names for different lifecycle facts in the restart path make it easy to clear or set the wrong one.
- **Refactor direction**: Rename `failing` to `start_error` and document it, and consider `gave_up` for `failed`. Document `stopping` as an explicit stop, distinct from hibernation.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r4-clarity-api-8` — Magic numbers: JSON-RPC error codes as bare literals

- **Category**: Code clarity
- **Pattern**: Magic numbers: JSON-RPC error codes as bare literals
- **Location**: crates/overlord/src/api/routes/mcp.rs:132 (-32700), :138 (-32600), :179 (-32601)
- **Evidence**: The MCP endpoint passes the JSON-RPC 2.0 reserved codes to rpc_error as unnamed integer literals: -32700 (parse error), -32600 (invalid request) and -32601 (method not found). The crate defines no constant for any of them outside tests.
- **Verification**: crates/overlord/src/api/routes/mcp.rs:132, :138 and :179 pass the JSON-RPC reserved codes -32700, -32600 and -32601 to rpc_error (mcp.rs:77) as bare literals; rg over crates finds no named constant for them outside tests (tests/api_mcp.rs:354,380). Meaning is only inferable from adjacent message text. Introducing PARSE_ERROR/INVALID_REQUEST/METHOD_NOT_FOUND constants in mcp.rs (not off-limits) changes no output; clarity-only, not a bug.
- **Impact**: These codes are protocol semantics that clients branch on. As bare negatives, their meaning shows only in the neighbouring message text, and a mistyped digit would not be noticed in review.
- **Refactor direction**: Declare PARSE_ERROR, INVALID_REQUEST and METHOD_NOT_FOUND constants in mcp.rs and use them at the three call sites.
- **Severity & priority**: Low · priority 30 · confidence 0.95
- **Status**: fixed

### `r4-clarity-daemon-1` — Inconsistent terminology / unresolvable port-history references in docs

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology / unresolvable port-history references in docs
- **Location**: crates/overlord/src/daemon/boot.rs:1-4; daemon/compose.rs:2,7,64,92,214; jobs/queue.rs:2,126; jobs/mod.rs:7; jobs/actions.rs:2; cron/run.rs:3; date_parse.rs:1; config/settings.rs:5,51; config/panel.rs:3; secrets/mod.rs:131; vocab.rs:8
- **Evidence**: 17 doc comments in the daemon slice cite 'layer 11', 'layer 14', 'layer 17', 'layer 19', 'plan Decision 1/2/3/4/7/9/10', 'plan Deviation 1' (e.g. boot.rs:3-4 'Layer 11 fills the jobs pass ... (plan Decisions 9, 10) ... owned here (Decision 7)'); 68 lines name the TypeScript original ('TS's agentLoop', 'TS's janitor.sweep', 'TS: the thrown class's name', 'in TS's PARTS order', boot.rs:1-3 'restoreLoop', 'runStartupSchedules', 'seedNewWorkspaces'). No plan document with these layer/decision numbers is in the code the reader has.
- **Verification**: The references exist: boot.rs:3-4 ('Layer 11 ... plan Decisions 9, 10 ... Decision 7'), compose.rs:2,7,64,92,214, jobs/queue.rs:2,126, jobs/actions.rs:2, cron/run.rs:3, date_parse.rs:1,85, config/settings.rs:5,51, config/panel.rs:3 and secrets/mod.rs:131 all cite layers, plan decisions or TS names that the code cannot resolve. These are comments only, so the impact is comprehension friction (low), not maintenance cost (medium). Rewriting or deleting them is behaviour-preserving.
- **Impact**: A reader (agent) cannot resolve the references, so the 'why' these comments are meant to carry is lost, and they describe a port's history rather than current behaviour; the repo convention says comments give the why.
- **Refactor direction**: Replace each 'layer N' / 'plan Decision N' / 'TS's X' with the current fact it stands for (which module fills the slot, why the choice holds), or delete it; keep TS names only where a wire format still depends on them.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r4-clarity-node-5` — Stringly-typed closed set

- **Category**: Code clarity
- **Pattern**: Stringly-typed closed set
- **Location**: crates/overlord/src/github_broker.rs:35-36 IssuedToken.source, :78, :103-104, :192; github_app/source.rs:20
- **Evidence**: `pub source: &'static str` documented as '`"account"` or `"app"`'; the same two literals are matched again when parsing TOKEN_SOURCE_SETTING (github_broker.rs:103-104) and written in two producers.
- **Verification**: IssuedToken.source is `&'static str` documented as "account" or "app" (github_broker.rs:35-36), produced at github_broker.rs:78 and github_app/source.rs:20 and parsed at github_broker.rs:103-104. An enum with as_str returning the same literals keeps every output identical.
- **Impact**: The set of sources lives only in a doc comment; a typo in a producer compiles and is reported to sessions verbatim.
- **Refactor direction**: Introduce `enum TokenSourceKind { Account, App }` with as_str/FromStr, used for both the setting and IssuedToken.source.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r4-clarity-rustlib-2` — Magic numbers: time-unit literals repeated beside an existing named constant

- **Category**: Code clarity
- **Pattern**: Magic numbers: time-unit literals repeated beside an existing named constant
- **Location**: overlord-core/src/state.rs: hhmm (l.242), iso_millis (l.283), parse_ts (l.319, 348), date_utc (l.362); overlord-core/src/clock.rs:80-85; overlord-db/src/citation.rs:31-33
- **Evidence**: clock.rs defines DAY_SECONDS (86_400.0) and to_ms (seconds * 1000.0), yet state.rs spells `86_400.0`, `3600.0`, `60.0`, `* 1000.0` and `1e6` inline in four functions (e.g. `days * 86_400.0 + hour * 3600.0 + minute * 60.0 + second`, `utc - sign * (number(hours) * 3600.0 + number(minutes) * 60.0)`). citation.rs repeats `/ 1000` and `% 1000`.
- **Verification**: clock.rs:80-85 defines DAY_SECONDS and to_ms, while state.rs:348 and :362 spell 3600.0/60.0/86_400.0 inline, state.rs:319 uses 1e6 and state.rs:242,283 use *1000.0; citation.rs:31-33 uses /1000 and %1000 (integer ms split, a different type). Named constants would be pure renames of literals; behaviour unchanged if f64 arithmetic order is kept.
- **Impact**: The same unit conversions are written two ways in one crate. A reader cannot tell whether 1000.0 means ms-per-second or something else, and clock's constants look unused for the job they exist for.
- **Refactor direction**: Add HOUR_SECONDS, MINUTE_SECONDS, MILLIS_PER_SECOND and MICROS_PER_SECOND next to DAY_SECONDS in clock.rs and use them in state.rs, citation.rs and date_utc. Use to_ms in hhmm/iso_millis where it is the same conversion.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r4-clarity-rustlib-4` — Misleading name / type: api_port returns a String, and the default is re-derived elsewhere

- **Category**: Code clarity
- **Pattern**: Misleading name / type: api_port returns a String, and the default is re-derived elsewhere
- **Location**: overlord-core/src/state.rs:376-380 (api_port); overlord-core/src/guard/rules/channels.rs:106-112 (calls_api)
- **Evidence**: `pub fn api_port(env:&Env) -> String` returns whatever text `OVERLORD_API_PORT` holds, unvalidated, while `API_PORT` is `u16 = 7380`. calls_api re-implements the same 'env override else API_PORT' lookup through the Probe (`probe.env("OVERLORD_API_PORT")?.unwrap_or_else(|| API_PORT.to_string())`), compared as a string against the URL capture.
- **Verification**: state.rs:377 `api_port(env) -> String` returns OVERLORD_API_PORT unvalidated or API_PORT.to_string(); channels.rs:106-111 repeats the same env-name/default rule through probe.env. The env var name lives in two places; a shared API_PORT_ENV const and a clearer name are behaviour-preserving (keep String return to avoid changing outputs).
- **Impact**: A function called `..._port` that yields a possibly non-numeric string, and a second copy of the lookup rule, so the env var name and the default live in two places.
- **Refactor direction**: Name it `api_port_text` (or return u16 after parsing, with the caller deciding the failure), and give the shared 'name the env var and default' rule one constant, `API_PORT_ENV`, used by both.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: partly fixed: name `api_port` kept (held upgrade/run.rs imports it), String return kept (outputs)

### `r4-clarity-web-3` — Magic seconds-to-milliseconds conversion repeated

- **Category**: Code clarity
- **Pattern**: Magic seconds-to-milliseconds conversion repeated
- **Location**: web/src/components/ui/animated-list.tsx:333,338,379,392; web/src/features/asks/AskDialog.tsx:400,411,415; web/src/components/ui/count.tsx:8
- **Evidence**: Eight sites write `MOTION_*_S * 1000` for the Web Animations API, while framer-motion call sites (Queued, Transcript, Navigator, DockSlot, SelectionBar) use the same constants in seconds. AskDialog also mixes ENTER_DELAY_MS (ms) with these in one options object.
- **Verification**: `MOTION_*_S * 1000` appears at animated-list.tsx:333,338,379,392, AskDialog.tsx:400,411,415 and count.tsx:8. Exporting derived *_MS constants is a pure rename and changes no values. The impact is minor.
- **Impact**: The unit is implied at each call site; an omitted `* 1000` would give a 1 ms animation with no type error. Readers must check the suffix of each constant to know the unit.
- **Refactor direction**: Export MOTION_*_MS companions from @overlord/core/tokens/motion (derived once) and use them for WAAPI/timer callers; keep *_S for framer-motion.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r4-clarity-web-4` — Duplicated blob-URL revoke delay literal

- **Category**: Code clarity
- **Pattern**: Duplicated blob-URL revoke delay literal
- **Location**: web/src/components/ImageViewer.tsx:76; web/src/features/theme/ThemeSection.tsx:71
- **Evidence**: Both call `setTimeout(() => URL.revokeObjectURL(url), 60_000)` with the same unnamed 60 s grace; only ThemeSection explains why (a comment). ImageViewer.tsx:238,247 also pass a bare `200` as pan/zoom animation time twice.
- **Verification**: ImageViewer.tsx:76 and ThemeSection.tsx:71 both use setTimeout(revokeObjectURL, 60_000). Only ThemeSection.tsx:70 explains the delay. A named shared constant preserves behaviour. The bare 200 ms in ImageViewer is minor.
- **Impact**: The reason for the delay is documented in one of two places; the value can drift. The 200 ms animation time is unexplained and repeated.
- **Refactor direction**: Add a named constant (REVOKE_AFTER_MS) in a shared lib/blobUrl helper that returns a revoking URL, and a named ZOOM_ANIMATION_MS in ImageViewer.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r4-clarity-web-6` — Inline clamp expressions with differing argument order

- **Category**: Code clarity
- **Pattern**: Inline clamp expressions with differing argument order
- **Location**: web/src/features/usage/ForecastPlot.tsx:64; web/src/features/usage/UsageLine.tsx:35; web/src/features/chat/navigator/Minimap.tsx:147; web/src/features/chat/navigator/Contents.tsx:31; web/src/features/chat/Composer.tsx:203; web/src/features/chat/useSuggestionAnchor.ts:29; components/ui/animated-list.tsx:215
- **Evidence**: Seven hand-written Math.min/Math.max clamps (some `Math.min(100, Math.max(0, x))`, others `Math.max(0, Math.min(x, hi))`), plus core/sessions/progress.ts:4 `clamp01` and components/cite/geometry.ts:22 `clamp(centre,size,width)` which is a differently-shaped clamp under the generic name.
- **Verification**: components/cite/geometry.ts:22-25 'clamp(centre,size,width)' keeps a box inside a frame, which is not a generic clamp, so the name misleads. The inline Math.min/Math.max clamps are cited only by line and differ in shape. A rename plus a shared clamp(value,min,max) is behaviour-preserving if each site keeps its bounds.
- **Impact**: Readers must decode nesting order to see the bounds; the generic name `clamp` in cite/geometry means 'centre a box in a width', which misleads.
- **Refactor direction**: One `clamp(value, min, max)` in lib/math (or core), used by these sites; rename cite/geometry's clamp to what it does (e.g. keepInside / centreWithin).
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: partly fixed: sites outside my files left

### `r4-complex-api-2` — Large middleware mixing auth routing, allowlist, audit and CSRF per principal

- **Category**: Appropriate complexity
- **Pattern**: Large middleware mixing auth routing, allowlist, audit and CSRF per principal
- **Location**: crates/overlord/src/api/gate.rs: gate (l.59-~156, ~98 lines)
- **Evidence**: One fn dispatches 2 public-path bypasses plus a 4-arm match on Principal; the Child arm has a 5-clause `||` guard (l.~97-104), then a second Child arm doing allowlist check, audit-entry closure, refusal audit, request run and success audit; the Session arm does CSRF refusal and cookie appending. `parts.extensions.insert(call); next.run(Request::from_parts(parts, body)).await` is repeated 4 times. ~12 branches, nesting 4.
- **Verification**: `gate` at crates/overlord/src/api/gate.rs:59-160 does combine the bypasses, a 5-clause Child guard (l.~95-101) and the audited-read and session arms. The insert+run pair repeats about 4 times. The reviewer counts about 12 branches, under the rubric's 15, and each repeat is two lines, so Low rather than Medium. Extracting child_may_call and a forward helper keeps behaviour unchanged.
- **Impact**: Security-critical routing logic is hard to review; each new principal rule edits this single function.
- **Refactor direction**: Extract `child_may_call(parts, path)` for the guard, `child_read(...)` for the audited-read arm and `session_response(...)` for the cookie/CSRF arm; add a `forward(parts, call, body, next)` helper for the repeated insert+run.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: fixed

### `r4-complex-api-4` — Exit handler with a long if/else-if state ladder and in-place state surgery

- **Category**: Appropriate complexity
- **Pattern**: Exit handler with a long if/else-if state ladder and in-place state surgery
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: exited (l.1178-1252, 74 lines, 6 params incl. self)
- **Evidence**: Takes the global state lock then clears 10 entry fields inline (child, ready, pid, calls, offered, protocol, forms, pending drain, ready_waiter...), then a 6-branch `if/else if` ladder (stopping, nap==Stopping, failing, sigterm, nothing-to-start, default) that mixes mutation (`next_start_at`, `settled`, `self.fail`) with deciding whether to drop the entry. entry_id/child_id/pid/session are passed together.
- **Verification**: `exited` at crates/overlord/src/rpc/supervisor/child.rs:1178-1252 does reset about 10 fields inline and then runs a 6-branch ladder that decides whether to drop the entry. Every branch is commented, and the whole body is one coherent exit concern, so Medium overstates it. Moving the resets into an Entry method and the ladder into a Disposition function is feasible. Log order must be kept: the stderr line comes before the drop line, and the persist happens under the lock.
- **Impact**: Restart/backoff policy is buried in field resets; adding an exit reason means editing a 70-line locked region.
- **Refactor direction**: Move the resets into `Entry::on_child_exit(&mut self, how)` and the ladder into `fn exit_disposition(entry, sigterm) -> Disposition { Drop(String)|Hibernate|Fail(String) }`; pass `ChildIds` (already exists) instead of three loose ids.
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: deferred: own ticket

### `r4-complex-api-6` — Long load routine with embedded filter closure side effects

- **Category**: Appropriate complexity
- **Pattern**: Long load routine with embedded filter closure side effects
- **Location**: crates/overlord/src/rpc/supervisor/mod.rs: load_stored (l.546-~640, 94 lines)
- **Evidence**: Phases: read store, reap orphan pids via JoinSet, filter through `self.dropped` with a closure that logs, pushes to `unrecorded` and mutates `claimed` (a 3-arm match inside `.filter`), rebuild entries under the state lock (nested if/if/else for resumable/hibernated), then log asleep and unrecorded after dropping the lock. 15 branches; `filter` closure has side effects on two outer collections.
- **Verification**: The `.filter` closure in `load_stored` at crates/overlord/src/rpc/supervisor/mod.rs:~572-596 logs, pushes to `unrecorded` and mutates `claimed` through `dropped`. That hides the data flow. A plain loop gives the same results, provided the order of the Drop log lines and the claims stays the same. The severity stays Low.
- **Impact**: Side effects inside `.filter` hide the data flow; restart-loading policy is hard to change safely.
- **Refactor direction**: Split into reap_orphans(kept), partition_kept(kept) -> (kept, unrecorded) as a plain loop, and install_entries(kept) -> (to_start, asleep).
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: partly fixed: the reap and install phases are still inline

### `r4-complex-api-10` — Function with 10 parameters, lint suppressed

- **Category**: Appropriate complexity
- **Pattern**: Function with 10 parameters, lint suppressed
- **Location**: crates/overlord/src/isolation/spawner.rs: spawn (l.186-244)
- **Evidence**: `#[allow(clippy::too_many_arguments, reason = "one spawn request's fields")]` with 10 params (conn, live, allowed, setpriv, user, argv, env, cwd, group, fds); the request's own fields (user, argv, env, cwd, group, fds) are passed loose. cli/mod.rs: run_leaf has 7 params (root, leaf, args, call, width, out, err).
- **Verification**: isolation/spawner.rs:186-197 `spawn` has 10 parameters under `#[allow(clippy::too_many_arguments)]`, including two adjacent `&str` (`user` and `cwd`). The caller at l.152-163 destructures `Request::Spawn` only to pass its fields loose. Passing a struct of those fields (plus `fds`) is behaviour-preserving. The `run_leaf` part of the finding was not verified.
- **Impact**: Argument-order mistakes (user/cwd, both &str) compile silently; the suppression hides the smell.
- **Refactor direction**: Introduce `SpawnRequest { user, argv, env, cwd, group, fds }` (the wire Request variant already carries them) and pass it with conn/live/allowed/setpriv; then remove the allow. Group run_leaf's width/out/err into a `Render` struct.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: partly fixed: run_leaf is unchanged (not verified, and it is cli/mod.rs's dispatcher)

### `r4-complex-daemon-13` — Data-clump parameter lists (7-8 params) with a lint suppression

- **Category**: Appropriate complexity
- **Pattern**: Data-clump parameter lists (7-8 params) with a lint suppression
- **Location**: crates/overlord/src/secrets/store.rs: SecretStore::write_on (line 283), record (line 243); secrets/self_service.rs: record (275), authorize (116); vigie/handoff.rs: hand_off (133)
- **Evidence**: write_on takes 8 params (conn, scope, name, sealed, hint, ts, kind, by) under `#[allow(clippy::too_many_arguments, reason="one row's columns and its journal entry")]`; `record` in store.rs takes 7 (conn, scope, name, kind, ts, by, hint) and a near-identical 7-param `record` exists in self_service.rs:275; `(scope, name)` appears together as a tuple `target` in some and as two separate args in others (inconsistent shape).
- **Verification**: SecretStore::write_on at crates/overlord/src/secrets/store.rs:283 takes 8 params under #[allow(clippy::too_many_arguments)] at 279-282, as claimed. The record at store.rs:243 takes 7 params and the record at self_service.rs:275 takes 7 params, but they insert into different tables (secret_events versus secret_tool_audit), so calling them near-identical overstates the duplication. The (scope, name) tuple versus separate-argument inconsistency is real. Refactor only.
- **Impact**: Two different `record` functions with overlapping argument sets for the same audit concept; swapping `by`/`hint` (both &str-ish) is not caught by types. The lint suppression hides the clump.
- **Refactor direction**: Introduce `struct SecretKey<'a>{scope, name}` and `struct Journal<'a>{ts, by, hint}` (or a `WriteEntry` struct) used by write_on, record, put and self_service::apply; remove the allow.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: partly fixed: vigie/handoff.rs `hand_off` belongs to another package

### `r4-complex-orch-8` — Repeated nested construct inside long method

- **Category**: Appropriate complexity
- **Pattern**: Repeated nested construct inside long method
- **Location**: crates/overlord/src/swarm/fallback.rs:485-585 Run::handle
- **Evidence**: 101 lines, 4 params, 5 early returns, 3 near-identical `FallbackEpisode::unmoved(r, Some(main_notice(agent, r, "...", &[format!(...)])))` constructions; resolve and move_to error arms each log with the same tracing shape.
- **Verification**: Run::handle in crates/overlord/src/swarm/fallback.rs (about lines 485-585) does contain three FallbackEpisode::unmoved(r, Some(main_notice(...))) constructions, on the resolve error, on target == r.model, and on the move_to error. The move-failure path also repeats the same tracing-plus-notice shape. The function has about four early returns. A not_moved helper taking the notice text, with the per-arm tracing kept at each call site, would preserve every log and event line, so the change is behaviour-preserving. Low severity is right; no failing path.
- **Impact**: Adding a failure kind copies another 12-line arm; the happy path (override → move → episode) is split by error plumbing.
- **Refactor direction**: A `not_moved(agent, r, why: String)` helper for the three unmoved-with-notice returns and `try_move` for override+move+rollback.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r4-complex-orch-10` — Flat dispatch with repeated per-arm validation

- **Category**: Appropriate complexity
- **Pattern**: Flat dispatch with repeated per-arm validation
- **Location**: crates/overlord/src/rpc/agent_commands.rs:159-284 AgentCommand::parse
- **Evidence**: 126-line match of 14 arms (CC ~25, though flat); each arm repeats `strict(fields, kind, &[..])?` then hand-parses fields; kind() at :287 repeats the same 14-name list in a second match.
- **Verification**: AgentCommand::parse in crates/overlord/src/rpc/agent_commands.rs:159-284 is a single match with 14 arms, each beginning with strict(fields, kind, &[..])?. The irregular arms are limit in get_model_picker, level in set_thinking_level and queue in remove_queued_message. kind() at about line 287 repeats the same 14 type names in a second match, so the two must be edited together. Moving the irregular parsers to named functions and deriving kind() from one table is behaviour-preserving, provided the error strings stay identical. Low severity, no failing path.
- **Impact**: Adding a command means editing parse and kind (and the key list) in lockstep; the long body hides the three irregular arms (limit, level, queue) among trivial ones.
- **Refactor direction**: Move irregular field parsers to named fns (`positive_limit`, `thinking_level`, `queue_of`) and keep one-line arms; derive kind() from one table.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: partly fixed: `kind()` keeps its own match (compiler-checked exhaustive over the enum; the parse↔kind lockstep is pinned by `parses_each_allowlisted_command`'s round trip)

### `r4-complex-rustlib-8` — Long function with nested state machine

- **Category**: Appropriate complexity
- **Pattern**: Long function with nested state machine
- **Location**: crates/overlord-core/src/guard/shell.rs:481 nesting (L481-560)
- **Evidence**: 77 logic lines, ~40 branch points, 4-5 levels deep: for > match token > Token::Word arm > two inner matches plus a 14-item matches! pattern; reads three pieces of state (open stack, head flag, deepest) and also applies a backtrack-depth check on `open.last()`.
- **Verification**: nesting() at crates/overlord-core/src/guard/shell.rs:481-560 holds the opener match (L503-512), closer match (L513-520) and a 14-word head matches! (L521-536) inline in the token loop, plus the BACKTRACK_DEPTH check (L541-549). Extracting pure word->Opener table helpers is behaviour-preserving; the loop's stack bookkeeping stays. Comprehension friction only, not a bug.
- **Impact**: Reserved-word tables are inline in the loop body; change to one table forces reading the whole state machine.
- **Refactor direction**: Extract `opens(word, open) -> Option<Opener>`, `closes(word, head) -> Option<Opener>` and `starts_command(word) -> bool` const-table helpers; the loop keeps the stack bookkeeping.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r4-complex-rustlib-9` — Long functions in git rule set, 10-field guard conditions

- **Category**: Appropriate complexity
- **Pattern**: Long functions in git rule set, 10-field guard conditions
- **Location**: crates/overlord-core/src/guard/rules/git.rs:1054 orchestrator_push (L1054-1128+) and :834 parse_push_args
- **Evidence**: orchestrator_push 75 logic lines, ~24 branches with 8 distinct early `refused()` returns, destructuring 6 of PushArgs fields in the signature and repeating `config_values(...).last().is_some_and(|v| !git_false(v))` twice; parse_push_args 71 lines, ~28 branches. judge_push (:1138) adds more positional params.
- **Verification**: orchestrator_push (crates/overlord-core/src/guard/rules/git.rs:1054-1128) repeats `config_values(..)?.last().is_some_and(|v| !git_false(v))` for push.followTags (L1091-1094) and remote.<name>.mirror (L1100-1101) and has many early refused() returns; parse_push_args (L834-901) is a long flag loop. Note plain_force (L1076-1084) intentionally differs from PushArgs.force (leases allowed), so an is_plain_force helper must keep that distinction. A config_true helper is a safe refactor; Low.
- **Impact**: Each refusal condition is a separate inline block; a new push config key needs another copy of the config-truthiness idiom.
- **Refactor direction**: Extract `config_true(key, ctx) -> Result<bool,_>` for the repeated `.last().is_some_and(!git_false)` idiom and `is_plain_force(args)` for the force-flag closure; keep orchestrator_push as an ordered list of named predicates.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: fixed

### `r4-complex-web-4` — Nested conditional chains repeated on one discriminant

- **Category**: Appropriate complexity
- **Pattern**: Nested conditional chains repeated on one discriminant
- **Location**: web/src/features/processes/RowActions.tsx RowActions (lines 60-238)
- **Evidence**: 180 lines, ~37 branch points. The `asking` state ('force'|'untrack'|'cancel') is switched in three separate places: the header ternary chain (lines ~176-206, itself nested 3 deep through queued/entry.service), the confirm onClick if/else-if chain, and the button-label ternary. `queued ? … : entry.service ? … : …` is repeated in endName, the dialog title and the description.
- **Verification**: RowActions.tsx switches on `asking` three times: the header ternary at lines 181-212, the confirm if-chain at ~218-226 and the label ternary at ~229. The queued/service ternary appears in endName (line 82), the dialog title and the description. With only three cases, all local to one file, this is comprehension friction rather than cross-file duplication, so it is low rather than medium. A lookup table can keep the texts exactly the same.
- **Impact**: Adding or renaming an action means editing four parallel conditionals that must stay in agreement, in one 180-line component.
- **Refactor direction**: Build one table, `ASK: Record<Asked, {title, description, verb, run}>`, plus an `endKind(entry)` ('queued'|'service'|'process') that maps to the end texts. Render the dialog from `ASK[asking]` and the confirm button from `ASK[asking].run(entry)`.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: fixed

### `r4-dead-daemon-2` — Unreferenced exports kept as a test oracle; constant duplicated by a literal

- **Category**: Dead code and unused artifacts
- **Pattern**: Unreferenced exports kept as a test oracle; constant duplicated by a literal
- **Location**: crates/overlord/src/session_access.rs lets_skill_through (lines 96-102) and DOCUMENTALIST_SKILLS (line 55) vs skills_default (lines 59-66)
- **Evidence**: pub fn lets_skill_through and pub const DOCUMENTALIST_SKILLS have no production reader. rg -w over crates/ web/src packages finds them only in the inline test only_the_lead_and_the_documentalist_start_with_research_and_cite_or_refuse (session_access.rs:669-677). The production skill filter is overlay_text (lines 268-287), which passes split(skills_spec) to omp as includeSkills/ignoredSkills and never calls lets_skill_through. skills_default hard-codes "-research,-cite-or-refuse" instead of building it from DOCUMENTALIST_SKILLS, so the constant has no effect on what ships.
- **Verification**: session_access.rs:55 DOCUMENTALIST_SKILLS and session_access.rs:98 lets_skill_through are pub, but only the inline test at session_access.rs:669-677 reads them. skills_default hard-codes "-research,-cite-or-refuse" (line 63) instead of deriving it from the constant, so the constant does not drive what ships. Putting both behind #[cfg(test)], or deriving the literal at compile time, preserves behaviour. This is not a BUG.
- **Impact**: Two pub items look like the authority on which skills a profile loads, but the daemon decides from a separate string literal. Changing DOCUMENTALIST_SKILLS changes only the test. lets_skill_through re-implements omp's include/ignore matching inside overlord, with no production caller to keep the two in step.
- **Refactor direction**: Build skills_default's deny list from DOCUMENTALIST_SKILLS, or drop the constant and keep the literal. Move lets_skill_through into the #[cfg(test)] mod tests as a test helper, or put it behind #[cfg(test)].
- **Severity & priority**: Low · priority 30 · confidence 0.88
- **Status**: fixed

### `r4-dead-node-2` — Half-built replica travel pipeline: snapshot ops never sent, artifacts dropped, restore code reached only by tests

- **Category**: Dead code and unused artifacts
- **Pattern**: Half-built replica travel pipeline: snapshot ops never sent, artifacts dropped, restore code reached only by tests
- **Location**: crates/overlord/src/node/replica.rs: generated_list (l.107-110), Restored (l.553), diverged_branch (l.547), restore_bundle (l.612-680), artifact_pieces/snapshot (l.507-545); crates/overlord/src/node/session.rs: Session::op Op::Snapshot arm and Session::snapshot (l.436-486)
- **Evidence**: rg 'OpBody {' over production crates finds one construction (node/approval.rs:554), and it always sends Op::Run, so Op::Snapshot, Op::Restore and Op::Fetch are never sent. The node answers Restore and Fetch with 'a node does not run {kind} ops yet' (session.rs:450-461). The Snapshot arm streams Body::Artifact frames that the central logs and drops at node/link.rs:1400-1405 ('not one this central handles yet'). restore_bundle, Restored, diverged_branch and generated_list have no production caller: rg finds only replica/tests.rs:390,400,492,615 and doc links (replica.rs:10, 551).
- **Verification**: restore_bundle/Restored/diverged_branch/generated_list (replica.rs:108,547-680) are called only from replica/tests.rs:390-615. The one production OpBody (approval.rs:554) is Op::Run, so the Snapshot handler (session.rs:436-449) is unreachable from the central, and Artifact frames are dropped at link.rs:1400-1405. The node code says 'not ... yet' (session.rs:461, link.rs:1402), so this is a deliberately staged protocol rather than forgotten code; downgraded to low. Removing it would delete tests; only a doc clarification (replica.rs:10) is safely feasible.
- **Impact**: Several hundred lines of git-bundle restore, divergence-branch and snapshot code (and their tests) are maintained, compiled into the daemon and described in the module docs as how replicas travel, but no production path runs them end to end. Readers tracing replica moves must find out on their own that this path is inert.
- **Refactor direction**: Either finish the central side (send Op::Snapshot, consume Body::Artifact, call restore_bundle) or remove the unreachable pieces (restore_bundle, Restored, diverged_branch, generated_list) and mark the Snapshot handler and module doc as protocol-only until the central uses them. Removing the central-only functions changes no production behavior.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: partly fixed: documented as protocol-only; no deletion

### `r4-dead-orch-1` — Test-only helper compiled into the production build (unused export)

- **Category**: Dead code and unused artifacts
- **Pattern**: Test-only helper compiled into the production build (unused export)
- **Location**: crates/overlord/src/store/sessions.rs: add_worker (lines 706-720)
- **Evidence**: rg -w add_worker crates finds no caller outside test code: the only non-tests/ hits are reviewer/dispatch.rs:206,245,575 and store/tokens.rs:147,165, all inside `#[cfg(test)] mod tests`; the other 79 uses are in src/tests/*. The doc comment says it is "`session add --profile worker`'s write", but the real `session add` (cli/verbs.rs:129 session_add) calls add_session + load_of directly and never calls add_worker. Because overlord is a lib crate (`pub mod store`), rustc's dead_code lint cannot flag it. Sibling test helpers in the same slice are gated: merge/slots/reviews.rs:522 ask_review_of_pr, swarm/alerts.rs:621 current_alerts, store/task_links.rs:558 link_of_task_pr and :752 link_slot, merge/ci.rs:315 rollup_of all carry #[cfg(test)].
- **Verification**: add_worker (crates/overlord/src/store/sessions.rs:707) has no production caller: the only uses outside src/tests are in #[cfg(test)] mod tests (reviewer/dispatch.rs:184,206,245,575; store/tokens.rs:143,147,165) and in node/offline/tests.rs:631. The real session_add (cli/verbs.rs:129) calls add_session directly (cli/verbs.rs:150), so the doc comment at sessions.rs:706 is misleading. Not a BUG; adding #[cfg(test)] and rewording the doc is behaviour-preserving and touches only files that are not off-limits.
- **Impact**: A reader trusting the doc comment looks for the worker write here and edits the wrong function; the production binary ships an unused export, and the convention for test helpers (#[cfg(test)]) is applied inconsistently.
- **Refactor direction**: Mark add_worker #[cfg(test)] (or move it to the shared test fixtures in src/tests/verb_support) and fix its doc comment to say it is a test fixture; no production behaviour changes.
- **Severity & priority**: Low · priority 30 · confidence 0.92
- **Status**: fixed

### `r4-dead-orch-2` — Test-only helper compiled into the production build (unused export)

- **Category**: Dead code and unused artifacts
- **Pattern**: Test-only helper compiled into the production build (unused export)
- **Location**: crates/overlord/src/store/tokens.rs: mint_session_token (lines 94-99)
- **Evidence**: rg -w mint_session_token crates: outside src/tests/* (16 files) the only uses are store/tokens.rs:146-197 inside its own `#[cfg(test)] mod tests`. Production code issues and retires session tokens as two separate steps instead: swarm/launch.rs:222 issue_session_token and :282 retire_session_tokens, cli/node.rs:299/353/468/550. Its doc comment ("The token of a session whose child starts on it now: issued, every earlier one retired") describes a launch path that does not call it. Not flagged by rustc because `pub mod store` is exported from lib.rs.
- **Verification**: mint_session_token (crates/overlord/src/store/tokens.rs:95) is used outside src/tests only by its own #[cfg(test)] tests (tokens.rs:143-197). Production code issues and retires tokens as separate steps through issue_session_token and retire_session_tokens, so the doc at tokens.rs:94 describes a path that is never taken. Not a BUG; gating it with #[cfg(test)] is behaviour-preserving and stays in files that are not off-limits.
- **Impact**: Two ways to mint a session token appear to exist; a maintainer changing token issuance may update the unused combined helper (exercised by tests) while launch.rs keeps the real path, so tests can pass on code production never runs.
- **Refactor direction**: Gate mint_session_token with #[cfg(test)] like the slice's other test helpers (ask_review_of_pr, link_of_task_pr, rollup_of) and reword its doc as a test fixture; production paths are unchanged.
- **Severity & priority**: Low · priority 30 · confidence 0.92
- **Status**: fixed

### `r4-design-daemon-5` — SRP / misplaced generic helpers: filesystem utilities io_error and write_if_changed live in the omp harness module

- **Category**: Design principle adherence
- **Pattern**: SRP / misplaced generic helpers: filesystem utilities io_error and write_if_changed live in the omp harness module
- **Location**: crates/overlord/src/omp.rs:309-327 io_error, write_if_changed
- **Evidence**: omp.rs is the module about launching omp (module doc l.1-12), yet io_error and write_if_changed are generic file helpers imported by unrelated modules: browser/mod.rs:21,194, isolation/session.rs:149,555, session_access.rs:24,325, skill_sources.rs:16 and skill_source_entries.rs:99,148. write_if_changed takes Option<Permissions> only to convert it back to a mode (`permissions.map(|p| p.mode())`), so isolation/session.rs:149 wraps a mode in Permissions::from_mode just to have it unwrapped. session_files/session.rs:209 keeps its own differently shaped io_error.
- **Verification**: omp.rs:309-327 defines generic io_error and write_if_changed (which converts Option<Permissions> back to a mode); they are imported by browser/mod.rs:21, session_access.rs:24, skill_sources.rs:16, skill_source_entries.rs:99,148, isolation/session.rs:149 (wraps mode in Permissions::from_mode),555, and tests/omp_readiness.rs:9. Moving them to atomic_file with an Option<u32> mode is behaviour-preserving (test import must follow, not deleted).
- **Impact**: Callers depend on the omp module for plain file I/O, and the write policy is split between atomic_file.rs and omp.rs, so a reader looking for 'how the crate writes a file' must find both.
- **Refactor direction**: Move write_if_changed (taking Option<u32> mode) and io_error into crate::atomic_file beside write, update the five importing modules, and drop the Permissions round-trip.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r4-design-rustlib-5` — Unnecessary indirection (KISS): forwarding wrapper (re-report of r3-design-rustlib-7; guard/mod.rs now free)

- **Category**: Design principle adherence
- **Pattern**: Unnecessary indirection (KISS): forwarding wrapper (re-report of r3-design-rustlib-7; guard/mod.rs now free)
- **Location**: crates/overlord-core/src/guard/mod.rs::record_spent (l.557-559) -> record_protected_pushes (l.562-)
- **Evidence**: `fn record_spent(ctx) -> Result<(), Stop> { record_protected_pushes(ctx) }` adds no logic; its two callers (l.518, l.544) and the doc reference at l.477 could name record_protected_pushes directly.
- **Verification**: record_spent (crates/overlord-core/src/guard/mod.rs:557-559) only forwards to record_protected_pushes (l.562). Its callers are at l.518 and l.544, and the Spend doc at l.477 names it. Inlining it and merging the two doc comments changes no behaviour and is trivial.
- **Impact**: An extra hop with two names for one action when tracing what a passing verdict writes.
- **Refactor direction**: Inline record_spent: merge its doc comment into record_protected_pushes (or rename that function record_spent) and call it from l.518/l.544.
- **Severity & priority**: Low · priority 30 · confidence 0.95
- **Status**: fixed

### `r4-design-web-2` — Duplicated logic (DRY): the inbox's filter menu re-implements the shared table's filter items and value summary

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): the inbox's filter menu re-implements the shared table's filter items and value summary
- **Location**: web/src/features/inbox/filters.tsx (FilterValues l.49-91, FilterMenu l.101-) vs web/src/features/table/filters.tsx (FilterItems l.38-68, FilterChip l.71-121); summary logic in packages/core/src/inbox/filters.ts dimSummary/chipSummary l.103-137 vs table/filters.tsx l.93-99
- **Evidence**: Both render DropdownMenuCheckboxItem rows with `closeOnClick={false}`, the same toggle `onChoose(on ? [...chosen, value] : chosen.filter((v) => v !== value))`, a truncating name span and an identical `pl-3 text-xs text-muted-foreground tabular-nums` count span. Each also has its own 'first two values +N' summary: dimSummary in core `${all.slice(0, 2).join(", ")} +${all.length - 2}`, and FilterChip inline `chosen.slice(0, 2)` … `+${chosen.length - 2}`. InboxPage.tsx:159 already uses useDataTable, but not the table's filter components.
- **Verification**: The DropdownMenuCheckboxItem row block, with closeOnClick={false}, the same toggle and the same count span, appears both in inbox/filters.tsx:71-87 and in table/filters.tsx:61-74. The real duplication is about 15 lines of JSX. The summary helpers are not duplicates: chipSummary (core filters.ts:131-137) shows the first value +N-1, and dimSummary orders values by the dimension. Neither matches FilterChip's chosen.slice(0,2) at table/filters.tsx:92-99, so merging the summaries would change the text shown. A shared row component with hideEmpty, mark and wrap options preserves behaviour. That is a small gain, so the severity is low rather than medium.
- **Impact**: Any change to how a filter value row looks or behaves (counts, empty hiding, a 'Show all' item, phone wrapping) has to be made twice, and the two already differ: only the inbox hides zero-count values and offers 'Show all', and only the table wraps names on phones (max-md:whitespace-normal).
- **Refactor direction**: Pull out one checkbox-values list component (values, chosen, counts, name/mark renderers, hideEmpty, onChoose) in features/table/filters.tsx, use it in both FilterItems and the inbox's FilterValues, and have one summary helper for the 'first two +N' text.
- **Severity & priority**: Low · priority 30 · confidence 0.7
- **Status**: fixed

### `r4-react-arch-2` — Rule 24: hand-written React.memo blanket while React Compiler is enabled (carry-over of r2-react-arch-3, partly fixed)

- **Category**: react-architecture
- **Pattern**: Rule 24: hand-written React.memo blanket while React Compiler is enabled (carry-over of r2-react-arch-3, partly fixed)
- **Location**: web/src/features/chat/{AskCard.tsx:223,Composer.tsx:106,Group.tsx:45,Message.tsx:163,Thinking.tsx:6,TicketCard.tsx:222,ToolCall.tsx:38}, web/src/features/settings/{Row.tsx:130,ScheduleRow.tsx:141}, web/src/features/files/FileBody.tsx:62, web/src/features/usage/ForecastPlot.tsx:279
- **Evidence**: web/vite.config.ts:59 runs `babel({ presets: [reactCompilerPreset()] })` and package.json pins babel-plugin-react-compiler 1.0.0, yet 11 components in scannable files are still `memo(function …)` (Markdown.tsx:411 also, but held). Only FileBody Block and ForecastPlot Plot carry a comment saying why they are memoised; the nine others (AskCard, Composer, Group, Message, Thinking, TicketCard, ToolCall, Row, ScheduleRow) have docstrings describing the component and nothing about the memo. The only parents that opt out of the compiler are the seven `"use no memo"` files in features/table, none of which render these components.
- **Verification**: web/vite.config.ts:59 enables reactCompilerPreset and memo(function …) wrappers exist at the cited lines (AskCard.tsx:223, Composer.tsx:106, Group.tsx:45, Message.tsx:163, Thinking.tsx:6, TicketCard.tsx:222, ToolCall.tsx:38, settings/Row.tsx:130, ScheduleRow.tsx:141, FileBody.tsx:62, ForecastPlot.tsx:279); only FileBody.tsx:55-61 and ForecastPlot explain the memo, Row.tsx:126-129's docstring does not. Removing a wrapper does not change rendered output, but some parents (e.g. Transcript.tsx, SessionChat.tsx, PendingDock.tsx) are off-limits and a compiler bail-out in a parent would make a memo load-bearing, so each drop needs a profile check; the wrapped files themselves are free to edit. Minor two-mechanism friction, not a defect with runtime impact.
- **Impact**: Two memoisation mechanisms run side by side and a reader cannot tell which of the nine uncommented wrappers is load-bearing; each wrapper adds a shallow prop-equality contract a new callback or object prop silently defeats.
- **Refactor direction**: For each uncommented wrapper whose parents are compiled, drop `memo` (keeping the named function) after a React DevTools Profiler check; where a profile shows it matters, keep it with a one-line why as FileBody and ForecastPlot do. One feature at a time; output is unchanged.
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: declined: dropping memo needs a Profiler check and parents (Transcript, SessionChat, PendingDock) are off-limits; a compiler bail-out there would make memo load-bearing.

### `r4-state-api-2` — Mutable global (thread-local memo) with a manual reset at only one entry point (re-report of r2-state-daemon-1; guard/facts.rs is newly free)

- **Category**: State management
- **Pattern**: Mutable global (thread-local memo) with a manual reset at only one entry point (re-report of r2-state-daemon-1; guard/facts.rs is newly free)
- **Location**: crates/overlord/src/guard/facts.rs: thread_local ASKED (l.297-300), forget (l.304), fetch_argv (l.318-331); crates/overlord/src/guard/check.rs: check (l.93-94), launches (l.178-200)
- **Evidence**: `thread_local! static ASKED: RefCell<HashMap<Vec<String>, Option<Facts>>>` memoises overlordd's fact answers for the life of the thread; fetch_argv returns the stored answer whenever one exists (l.322-324) and only forget() clears it. check() calls `super::facts::forget()` as its first statement (check.rs:94); the sibling entry point launches() builds the same HostProbe (check.rs:~190) and runs builds_launch, whose probe fact methods reach facts::fetch, without calling forget().
- **Verification**: thread_local ASKED (guard/facts.rs:297-300) memoises facts until forget() (l.304); check() resets it first (guard/check.rs:94) but launches() (check.rs:178-200) builds a HostProbe without calling forget(), and the probe's fact methods (guard/host.rs:334,345,356,514,571) go through fetch_argv's memo (facts.rs:321-331). Latent only: each CLI verb is one request per process, so no stale answer occurs today (not a BUG). Moving the memo into the per-call HostProbe and deleting ASKED/forget is behaviour-preserving.
- **Impact**: Any guard entry point that forgets the manual reset (launches today) can answer from facts read for an earlier request on the same thread; tests must know about the hidden thread-local to stay isolated. Latent today because each CLI verb runs one request per process.
- **Refactor direction**: Move the memo into the per-call HostProbe (a RefCell<HashMap<Vec<String>, Option<Facts>>> field beside scan_warning) and make fetch/fetch_protected take it (or become HostProbe methods); delete ASKED and forget(). check and launches then get a fresh cache by construction.
- **Severity & priority**: Low · priority 30 · confidence 0.7
- **Status**: declined: behaviour change

### `r4-state-api-3` — Process-wide cache split across two public functions the caller must sequence (global TTL cache with check-then-use protocol)

- **Category**: State management
- **Pattern**: Process-wide cache split across two public functions the caller must sequence (global TTL cache with check-then-use protocol)
- **Location**: crates/overlord/src/guard/facts.rs: static PROTECTED (l.52-53), protected_of (l.61-79), protected_cached (l.102-109), protected_read insert (l.157-160); caller crates/overlord/src/cli/guard.rs:70-80
- **Evidence**: PROTECTED is a LazyLock<Mutex<HashMap<String,(f64,Vec<String>)>>> written by protected_read and read by both protected_of and protected_cached, the TTL filter `now - at < PROTECTED_TTL_S` duplicated at l.73 and l.108. cli/guard.rs must first call protected_cached(repo, now) to decide whether to mint a real GitHub token or pass the placeholder GhAuth::active(), then call protected_of, which re-reads the global; correctness of the placeholder auth relies on the caller passing the same `now` to both calls.
- **Verification**: PROTECTED (guard/facts.rs:52-53) is read by protected_of (l.68-74) and protected_cached (l.103-109) with the TTL filter duplicated, and cli/guard.rs:72-79 must call protected_cached before protected_of to decide whether to mint a token or pass GhAuth::active(). No race: both calls use the same ctx.now and entries are only overwritten with newer timestamps, so a cached hit cannot turn into a miss in between; not a BUG. A single cache accessor that mints auth only on a miss is behaviour-preserving; cli/guard.rs and guard/facts.rs are not off-limits.
- **Impact**: The cache's hit/miss protocol leaks into the CLI verb: a new caller that skips protected_cached either mints a token every time or, passing a placeholder auth, gets a refused read on a miss. The global also outlives tests and is shared across them.
- **Refactor direction**: Keep the cache behind one owner (a ProtectedBranches struct held by the daemon deps) exposing a single `get(repo, now, mint_auth: impl FnOnce() -> Fut<GhAuth>)` that mints auth only on a miss; drop protected_cached and the duplicated TTL check.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r4-state-daemon-7` — Hand-rolled shared flags around a detached watcher thread

- **Category**: State management
- **Pattern**: Hand-rolled shared flags around a detached watcher thread
- **Location**: crates/overlord/src/processes/runner.rs: run_admitted (l.545-600)
- **Evidence**: Three shared cells (`flag: Arc<AtomicBool>`, `stop: Arc<AtomicBool>`, `tail: Arc<Mutex<Option<String>>>`) are cloned into an unjoined `std::thread::spawn`; the comment 'The watcher ends at its next look; nothing waits for it' (l.590) confirms the thread outlives the call by up to one tick plus one blocking `queue.state` HTTP round trip, possibly after `queue.done` was sent.
- **Verification**: BUG (minor race): in processes/runner.rs:563-575 the detached watcher checks stop only at the top of its loop. If stop is set and queue.done is sent (l.597-598) while the watcher is inside queue.state (l.564), the watcher can still call queue.output (l.570) after done. The comment at l.596 confirms that nothing waits for the watcher. The window is one blocking call and the effect is a stray output report, so low. Re-checking stop before output, or joining the thread off the runtime before done, fixes it.
- **Impact**: The watcher can still call `queue.output(&id, …)` after `queue.done(&id, code)`; state ownership is spread over three cells whose protocol lives only in comments.
- **Refactor direction**: Group the cells in one struct owned by a small `Watcher` handle whose drop/stop joins the thread (or use `spawn_blocking` + a `watch` channel), and call `queue.done` only after the watcher stopped.
- **Severity & priority**: Low · priority 30 · confidence 0.7
- **Status**: ticket: quality-r4-minor-bugs (behaviour change: the race fix changes when output is reported)

### `r4-state-orch-2` — Slot state transitions written as raw SQL outside the slots state-machine module

- **Category**: State management
- **Pattern**: Slot state transitions written as raw SQL outside the slots state-machine module
- **Location**: crates/overlord/src/merge/land.rs lines 508-530, 643-665, 712-730, 946-965, 1070-1085, 1129-1150 (adopt/renumber/wait/bring-up-to-date/send_back/blocked)
- **Evidence**: Six hand-written `UPDATE merge_slot ... WHERE workspace=? AND slot_no=? AND state='called' AND head_sha=?` statements, two of which change state (`state='preparing'` at 1072, `state='ready', called_ts=NULL, expires_ts=NULL` at 1131) with literal state strings, each followed by its own event() call. merge/slots/transitions.rs and slots/settle.rs (settle.rs:141 uses state.as_str()) own the typed SlotState transitions, so the called-slot compare-and-set and the called->ready/preparing transitions exist in two modules.
- **Verification**: merge/land.rs:510, 645, 715, 759, 948, 1072 and 1131 hand-write the `WHERE workspace=? AND slot_no=? AND state='called' AND head_sha=?` compare-and-set; send_back (1072) and blocked (1131) use literal target states, while transitions.rs:141-160 holds the typed set_state. The SET clauses differ per site, so a shared helper only factors out the WHERE clause, the event and the written>0 check. Nothing shows send_back's untouched called_ts to be a bug, so this is lower than medium. The same SQL, transaction and event order can be kept.
- **Impact**: The slot state machine is split: a change to what leaving `called` must reset (e.g. called_ts/expires_ts, reviewer, phase_ts) has to be found in land.rs's literals as well as transitions.rs; send_back does not clear called_ts/expires_ts while blocked does, a divergence nothing enforces.
- **Refactor direction**: Add a slots-module function `update_called(db, slot, set, event)` (compare-and-set on state=Called and head_sha, SlotState::as_str for any target state, event logged on success) and route the six land.rs writes through it.
- **Severity & priority**: Low · priority 30 · confidence 0.7
- **Status**: fixed

### `r4-state-rustlib-3` — Duplicated mutable source of truth

- **Category**: State management
- **Pattern**: Duplicated mutable source of truth
- **Location**: crates/overlord-core/src/guard/rules/context.rs ShellDefs::positional (l.178) vs Ctx::positional (l.221); copy_defs (l.301-310), replace_defs (l.313-323), isolated (l.372-386); crates/overlord-core/src/guard/mod.rs l.608
- **Evidence**: At the root, `Ctx.positional` is an `Rc::clone` of `defs.borrow().positional` (guard/mod.rs:608), so the same cell is reachable two ways. `isolated` gives the child a fresh `Ctx.positional` and also a separate copied cell in `copy_defs(&ctx.defs)`, so in a child the two diverge. The interpreter only reads and writes `ctx.positional` (dispatch.rs:394,502,950,968,974; expand.rs:55,111,194), while `replace_defs` reads `from.positional` through defs.
- **Verification**: root_ctx aliases Ctx.positional to defs.positional (crates/overlord-core/src/guard/mod.rs:608), while replace_defs reads from.positional through defs (context.rs:313-323). isolated gives the child a fresh Ctx.positional, and copy_defs also copies a separate positional cell that nothing reads (context.rs:300-310,372-386). So the invariant 'the two cells alias at the root' holds at one site only. Behaviour is correct today. Keeping one source and passing the root positional to replace_defs is a local, behaviour-preserving refactor.
- **Impact**: Whether `set --` reaches the session's saved definitions depends on the two Rcs still being aliased, an invariant held only at one construction site (guard/mod.rs:608, repeated in the context.rs test at l.575). A new context constructor that builds them independently would silently drop positional updates from the committed session state.
- **Refactor direction**: Keep positional parameters in one place: drop `positional` from `ShellDefs`, keep `Ctx.positional` as the frame cell, and have replace_defs take the root frame's positional explicitly (e.g. `replace_defs(into, &defs, &root_positional)`).
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: fixed

### `r4-arch-node-4` — Circular dependency / misplaced orchestration (node enrollment)

- **Category**: Architecture coherence
- **Pattern**: Circular dependency / misplaced orchestration (node enrollment)
- **Location**: crates/overlord/src/mimic/node_keys.rs: enroll (l.29-68), revoke_key (l.75-~100); crates/overlord/src/node/http.rs: enroll_node (l.~44-75); crates/overlord/src/node/enroll.rs: pending/redeem
- **Evidence**: The node enrollment flow lives in the mimic module: mimic::node_keys::enroll takes the ENROLLING lock, calls node::enroll::pending, mints the hub instance, then node::enroll::redeem (node_keys.rs:15-16,37,51); revoke_key calls node::registry::forget_mimic_instance. node/http.rs:21 calls mimic::node_keys::enroll, and node/identity.rs:299-370, node/run.rs:27-28,77-84 import mimic::config/sync/models_yml. node::enroll's own doc (l.3) points readers to crate::mimic::node_keys::enroll. So node -> mimic -> node.
- **Verification**: mimic/node_keys.rs:15-16 imports node::enroll and node::registry and runs enroll (l.29-68 with ENROLLING lock) and revoke_key (l.75); node/http.rs:21 calls mimic::node_keys, and node/identity.rs:299-370, node/run.rs:27-28,77-84 use mimic config/sync/models_yml; node/enroll.rs:3 points readers to mimic. The cycle is real but it is placement friction across a small flow, not duplicated logic, so low. Moving orchestration into node and leaving mimic the hub-instance ops is feasible.
- **Impact**: The steps of enrolling or revoking a node are spread over node/http.rs, mimic/node_keys.rs, node/enroll.rs, node/registry.rs and cli/node.rs; changing the enrollment protocol requires edits in mimic, and mimic cannot be built or tested without node's registry.
- **Refactor direction**: Move the enroll/revoke orchestration into node (e.g. node::enroll::enroll_with_hub and node::registry::revoke_with_hub) and have mimic expose only the hub-instance operations (mint/remove by instance name via HubAdmin). node then depends on mimic one way; mimic no longer imports node.
- **Severity & priority**: Low · priority 28 · confidence 0.75
- **Status**: declined: wide move

### `r4-complex-rustlib-10` — Long function with many early returns across abstraction levels

- **Category**: Appropriate complexity
- **Pattern**: Long function with many early returns across abstraction levels
- **Location**: crates/overlord-core/src/guard/rules/gh.rs:311 api (L311-388)
- **Evidence**: 77 logic lines, ~29 branches: argv parsing (verb/fields/bodies), documentalist policy, graphql mutation sniffing (`to_lowercase().contains("mutation")`), scope resolution and classify in one body.
- **Verification**: api() at crates/overlord-core/src/guard/rules/gh.rs:311-388 mixes argv parsing (L317-334), body reading via read_body closure (L339-362), verb inference (L366-374), graphql mutation sniffing (L376-378), documentalist policy (L379-381) and classify (L382-387). Splitting a parse step out is behaviour-preserving if read_body order and errors are kept; Low friction, not a bug.
- **Impact**: HTTP-verb inference, body collection and policy are all in one function; hard to test the argument parser without the policy.
- **Refactor direction**: Split `parse_api_args(args) -> ApiArgs{verb,endpoint,bodies,field_map,unknown}` from the verdict.
- **Severity & priority**: Low · priority 28 · confidence 0.8
- **Status**: fixed

### `r4-arch-daemon-3` — Leaky abstraction: the Vigie webhook domain module answers in HTTP status codes and persists the generated API schema type in its inbox table

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: the Vigie webhook domain module answers in HTTP status codes and persists the generated API schema type in its inbox table
- **Location**: crates/overlord/src/vigie/events.rs:32-35 (use crate::api::schema::{VigieEventResult, VigieEventTaken, ...}), :107-122 Answer/error, :161-170 duplicate, :176-179 busy, :377-420 remember/apply
- **Evidence**: vigie/events.rs (event effects: pins::end_todo, inbox dedupe) builds `Answer { status: u16, body: VigieEventTaken }` with literal 200/503 codes and imports wire types from the generated crate::api::schema. remember() stores `serde_json::to_string(&result)` of the generated VigieEventResult in vigie_inbox.result, and duplicate() reads it back with `serde_json::from_str::<VigieEventResult>(result).ok()`, so the persisted format is whatever the generated schema serializes to. The route api/routes/vigie.rs only forwards Wire to receive().
- **Verification**: vigie/events.rs:32 imports types from the generated crate::api::schema. Answer at events.rs:109-122 carries a u16 status, with literal 200 in duplicate() at :161-170 and 503 in busy() at :176-179. The inbox row stores serde_json::to_string(&result) at :400 and is read back with from_str::<VigieEventResult>(..).ok() at :162, so a reshaped generated type would silently drop old results. The schema is regenerated deliberately, so this is a coupling risk, not a present BUG. A domain outcome type plus its own stored serde type, translated in api/routes/vigie.rs, keeps the same wire bytes and does not touch the generated schema.rs.
- **Impact**: A regeneration of api/schema.rs that renames or reshapes a VigieEvent* type changes the DB row format; old inbox rows then fail to parse and duplicate deliveries silently answer without their result (`.ok()` -> None). The domain logic cannot change or be tested apart from the HTTP schema.
- **Refactor direction**: Have vigie::events return a domain outcome enum (Taken/Duplicate/Ended/Refused{busy|auth}) and store its own serde type in vigie_inbox; translate to status codes and api::schema bodies in api/routes/vigie.rs.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: deferred: own ticket

### `r4-arch-node-6` — Misplaced responsibility (upgrade failure reporting in the offline module)

- **Category**: Architecture coherence
- **Pattern**: Misplaced responsibility (upgrade failure reporting in the offline module)
- **Location**: crates/overlord/src/node/offline.rs: upgrade_failure_notice (l.437-447), tell_upgrade_failures (l.449-477), NodesPass::run (l.479-500); node/link.rs: Body::Load arm of take (~l.1248-1270), upgrade_failures field
- **Evidence**: offline.rs's module doc (l.1-19) covers silent nodes, parking and the user's choice only, yet it hosts the node-upgrade failure notice: composing its text, resolving the host workspace via store::workspaces::host_workspace(.., "OVERLORD_UPGRADE_WORKSPACE") and calling notice::tell_main. The facts are collected in link.rs (Links.upgrade_failures pushed in take's Load arm) and drained by NodesPass, which exists for offline settling.
- **Verification**: node/offline.rs hosts upgrade_failure_notice (l.437-447) and tell_upgrade_failures (l.449-477, host_workspace with OVERLORD_UPGRADE_WORKSPACE at l.456), called from NodesPass::run (l.482), though the module is about silent/parked nodes. Moving the two functions to an upgrade-oriented module, still called at the same point in NodesPass, keeps notice order.
- **Impact**: Node self-upgrade is spread over follow.rs (node side), link.rs (collect) and offline.rs (notify); a reader of the upgrade path does not find its notice, and offline.rs changes for upgrade wording.
- **Refactor direction**: Move upgrade_failure_notice/tell_upgrade_failures into a node upgrade module on the central side (e.g. node/follow_central.rs or beside follow.rs) and have NodesPass call it, or give it its own Pass. No behaviour change.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: fixed

### `r4-arch-orch-7` — Misplaced shared types: crate-wide future alias owned by rpc backend, duplicated as swarm::tickets::HookFuture (re-report of r3-arch-orch-3, partial)

- **Category**: Architecture coherence
- **Pattern**: Misplaced shared types: crate-wide future alias owned by rpc backend, duplicated as swarm::tickets::HookFuture (re-report of r3-arch-orch-3, partial)
- **Location**: crates/overlord/src/rpc/backend.rs:23 (pub type BoxFuture); swarm/tickets.rs:16 (pub type HookFuture); users lavish/archive.rs:18, memory/hooks.rs:24, swarm/build_cache.rs:26, swarm/retire_on_close.rs:21
- **Evidence**: HookFuture<'a> = Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'a>> is exactly rpc::backend::BoxFuture<'a, ()>; 41 non-test files import rpc::backend::BoxFuture for pass/hook traits unrelated to the RPC backend (e.g. daemon/boot.rs:94, ci_main/pass.rs:108, api/setup.rs:18).
- **Verification**: swarm/tickets.rs:16 HookFuture<'a> is identical to rpc::backend::BoxFuture<'a, ()> (rpc/backend.rs:23), and BoxFuture is imported from rpc::backend by about 60 files unrelated to RPC (e.g. daemon/boot.rs:18, github_broker.rs:11). The type-alias move is mechanical with no runtime effect. Note that usage/status.rs:26 defines a different BoxFuture (no Result), which must keep its own name.
- **Impact**: Every pass and hook module depends on rpc for a generic type, and the same type is spelled two ways.
- **Refactor direction**: Move BoxFuture to a neutral crate::future module (re-export from rpc::backend during the move is unnecessary: re-point imports), replace HookFuture with BoxFuture<'a, ()>.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: partly fixed: importers outside this package still reach `BoxFuture` through the `rpc::backend` re-export

### `r4-arch-orch-8` — Flat oversized module with a stale map (re-report of arch-orch-6; swarm files no longer held)

- **Category**: Architecture coherence
- **Pattern**: Flat oversized module with a stale map (re-report of arch-orch-6; swarm files no longer held)
- **Location**: crates/overlord/src/swarm/mod.rs:1-58 (52 flat `pub mod`); largest part_edit.rs 1665, waiting_on.rs 1452, worktree.rs 1190, stack.rs 1026, waits.rs 1008
- **Evidence**: swarm is one flat directory of 52 public modules (~23.5k LOC) mixing ticket/session life, briefs, rules, waits, git/worktree, PR facts, alerts/health and prompt parts. The mod.rs header is still a build-history note ('Later layers add the verbs ... (11)', '10's') rather than a map. No swarm file is in held4.tsv.
- **Verification**: crates/overlord/src/swarm/mod.rs:7-58 declares 52 flat `pub mod`s with no family grouping, and the module doc at swarm/mod.rs:1-5 is a build-history note ('Later layers add the verbs ... (11)', '10's') rather than a map. No swarm file is listed in held4.tsv, so the area is scannable. This is comprehension friction, not a behaviour defect: low fits. A move into family sub-modules with `pub use` re-exports from swarm/mod.rs keeps every `crate::swarm::<name>` path, and the doc rewrite is pure prose.
- **Impact**: No visible boundary between families; any module imports any other, and locating a behaviour means scanning 52 names.
- **Refactor direction**: Group into sub-modules by family (life, brief, rules, waits, worktree, pr, alerts, parts) with re-exports from swarm/mod.rs, and rewrite the module doc as a map. File move only.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: partly fixed: module doc rewritten as a family map; the file moves into sub-modules declined (risky churn)

### `r4-arch-web-2` — Shared page shell owned by a feature: asks/WorkspacePage is a fan-in hub

- **Category**: Architecture coherence
- **Pattern**: Shared page shell owned by a feature: asks/WorkspacePage is a fan-in hub
- **Location**: web/src/features/asks/WorkspacePage.tsx:1-8; web/src/components/panel/PanelPage.tsx (askDialog prop)
- **Evidence**: WorkspacePage is 8 lines: PanelPage with askDialog={AskDialog} bound. It is imported by 11 other features (brief/Brief.tsx:11, chat/OwnerAsks.tsx:9, chat/Stopped.tsx:10, home/NeedsYou.tsx:12, inbox/InboxPage.tsx:19, memory/MemoryPage.tsx:41, notify/Centre.tsx:12, processes/ProcessesPage.tsx:19, roles/RolesPage.tsx:9, schedules/SchedulesPage.tsx:8, sessions/TicketsPage.tsx:14). Because components/ may not import features, the dependency is injected with a prop and re-bound in a feature file, so every list page depends on features/asks (AskDialog, 637 lines) just to get its page frame. The same layering workaround is done differently for the header edge (page/PageHeader.tsx HeaderEdgeContext, provided by the shell).
- **Verification**: WorkspacePage.tsx:1-8 binds AskDialog to PanelPage (askDialog prop, PanelPage.tsx:54), and 11 features import it. Shell.tsx:274 solves a similar problem with a context (HeaderEdgeContext). This is an inconsistency of mechanisms, not duplicated logic, so it is low. Deleting WorkspacePage means editing the off-limits files chat/Stopped.tsx:10 and home/NeedsYou.tsx:12.
- **Impact**: features/asks becomes a dependency of nearly every page feature and of notify/home/chat for AskRow/NeedsBand; two different mechanisms (prop re-binding and context) solve the same 'shared component needs a feature's UI' problem, so a reader cannot predict which one to use. A new list page must remember to use WorkspacePage rather than PanelPage or silently loses the ask dialog.
- **Refactor direction**: Provide the ask dialog once through a context at the shell (as HeaderEdgeContext does), have PanelPage read it, and delete WorkspacePage so pages import components/panel/PanelPage directly; the 11 imports of features/asks/WorkspacePage disappear.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-clarity-api-5` — Misleading docs: items defined by their removed TypeScript ancestor (same pattern as r3-clarity-rustlib-3, never reported for this slice)

- **Category**: Code clarity
- **Pattern**: Misleading docs: items defined by their removed TypeScript ancestor (same pattern as r3-clarity-rustlib-3, never reported for this slice)
- **Location**: crates/overlord/src/api/http.rs:26,53,62,65,171,273,340; api/files.rs:76,171,605; api/routes/commands.rs:6,211,221; api/routes/events.rs:27,30; api/routes/panel/mod.rs:10,39,57; api/session_tree.rs:31,361; api/web.rs:47; api/setup.rs:17,28; cli/mod.rs:1,474,541,629; cli/guard.rs:450; guard/host.rs:26,56,65,83,91,145,162; guard/session.rs:74,197,268; guard/check.rs:28,192; rpc/supervisor/mod.rs:8,264; rpc/supervisor/child.rs:51,118; session_host.rs:443
- **Evidence**: About 50 non-test doc comments in the slice define a Rust item by a TS name, e.g. http.rs:26 `/// Who called (TS \`Principal\`).`, http.rs:62 `mapped as \`app.onError\` maps TS's errors`, rpc/supervisor/mod.rs:264 `/// TS compared entry objects: a new entry gets a new id.`, cli/mod.rs:474 `/// The TS tree at the baseline`, guard/host.rs:26 `(TS \`FILE_MAX\`)`. The repository holds no such TS source.
- **Verification**: Verified sample: api/http.rs:26,53,62,65,171,273,340, guard/host.rs:26,56,65,83,91,145,162, cli/mod.rs:1,474,541,629, routes/commands.rs:6,211,221, supervisor/mod.rs:8,264, child.rs:51,118 all define items by TS names (e.g. `(TS `Principal`)`, `frame.safeParse`). Some carry the only rationale (mod.rs:264, child.rs:118, cli/mod.rs:629) in terms of absent code. Doc-only fix; none of the cited files is off-limits (api/mod.rs is, but is not cited).
- **Impact**: The cited names cannot be looked up, so the comment explains nothing to a reader, and some (mod.rs:264, child.rs:118 `frame.safeParse`) give the why only in terms of code that is gone.
- **Refactor direction**: Strip the `(TS …)` parentheticals, and where the TS reference carried the reason (mod.rs:264, child.rs:51/118, commands.rs:6, cli/mod.rs:629), restate it in Rust terms. Docs only, no behaviour change.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r4-clarity-daemon-3` — Inconsistent terminology: `key` means two different things, shadowed in one function

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: `key` means two different things, shadowed in one function
- **Location**: crates/overlord/src/plugins/api.rs:~220-232 (workspace-key check then `let key = grants::grant_key(...)`); crates/overlord/src/plugins/grants.rs:209-233 allow/state_of
- **Evidence**: Across the daemon slice `key: &str` is the workspace key (30 params in reviewer/requests.rs, 17 in watcher/store.rs, plugins/shown.rs:16-41). In plugins/api.rs the same function formats 'plugin `{id}` is hidden in workspace {key}' and then rebinds `let key = grants::grant_key(&manifest.permissions, &components);` to a permissions hash passed to `grants::state_of(&key, ...)`. grants.rs `allow(db, plugin_id, key, now)` writes `key` into column `key_sha256`, and plugins/settings.rs `setting_id(plugin_id, key)` uses a third meaning (setting key).
- **Verification**: plugins/api.rs:213-224 binds the workspace `key` inside `if let Some(key) = &call.project`. api.rs:229 then binds `let key = grants::grant_key(...)`, which is a different concept but in a different scope, so this is not shadowing within one scope as the finding claims. grants.rs:210 allow(.., key, ..) stores `key` into key_sha256, and state_of at :228 compares it the same way. Overloading the name is real but minor. Renaming it to key_sha256 or grant_key is purely local.
- **Impact**: One identifier for three concepts in one module, with shadowing inside a single function, invites passing the workspace key where the grant hash is expected (both &str).
- **Refactor direction**: Name the grant hash `grant_key` / `key_sha256` in plugins/api.rs and grants.rs (`allow(db, plugin_id, key_sha256, now)`, `state_of(key_sha256, ...)`), and keep `key` for the workspace key only.
- **Severity & priority**: Low · priority 25 · confidence 0.7
- **Status**: partly fixed: api/routes/plugins.rs (another package) keeps `key` for the grant key

### `r4-clarity-node-4` — Opaque planning-document codes in code comments

- **Category**: Code clarity
- **Pattern**: Opaque planning-document codes in code comments
- **Location**: crates/overlord/src/node/move.rs:1,18,21,23,46,144-146; node/replica.rs:1; node/session.rs:1,14,139; node/offline.rs:2,56; node/lease.rs:1,50; node/transcript.rs:2; node/transfer.rs:1; node/approval.rs:1,36,556; node/run.rs:32; node/uplink.rs:48; node/enroll.rs:1; node/identity.rs:1
- **Evidence**: ~38 references such as 'plan T9', 'plan T8', 'plan T10', 'decision D5's layout', '(D8)', 'D9', 'N3, N4', 'security finding NODE-5'. Plan task numbers name work items of docs/design/distributed-overlord/plan.md, not behaviour; approval.rs:556 already rotted ('before replica leases (plan T8)').
- **Verification**: Plan task codes appear in comments (approval.rs:1,556; move.rs:1,21; session.rs:1,14,139; offline.rs:2; lease.rs:50; transfer.rs:1; transcript.rs:2) and one has rotted (approval.rs:556). Decision codes are paired with the design-doc path so are less opaque, but plan Tn references are work-item IDs that go stale. Comment-only edit.
- **Impact**: A reader must open plan.md/decisions.md to decode a comment, and task-number references go stale as the plan completes (one already has).
- **Refactor direction**: Drop 'plan Tn' references; replace bare decision codes with the one-line rule they stand for (keep a doc link once in the module header if needed).
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: fixed

### `r4-clarity-node-6` — Magic number inside a named constant

- **Category**: Code clarity
- **Pattern**: Magic number inside a named constant
- **Location**: crates/overlord/src/node/node_exec.rs:62 EXEC_ANSWER_GRACE
- **Evidence**: `Duration::from_secs(30 + EXEC_CONFIRM_WITHIN.as_secs())`; the doc says the 30 s covers 'its stop, its drain and the frame's way back', while KILL_GRACE (2 s) and DRAIN_GRACE (500 ms) are named constants in the same file (lines 194-196).
- **Verification**: node_exec.rs:62 adds a bare 30 s to EXEC_CONFIRM_WITHIN while its doc (lines 60-61) attributes it to stop, drain and transit, and KILL_GRACE/DRAIN_GRACE are named at lines 194-196. Naming the margin (keeping its value 30 s) preserves behaviour.
- **Impact**: The margin's composition is not computable from the named parts; changing KILL_GRACE/DRAIN_GRACE leaves the 30 unchanged with no link.
- **Refactor direction**: Name the margin (e.g. EXEC_RETURN_MARGIN) or express it from KILL_GRACE + DRAIN_GRACE + a named transit allowance.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r4-clarity-orch-6` — Shadowed names and an uninformative single-letter for the main domain type

- **Category**: Code clarity
- **Pattern**: Shadowed names and an uninformative single-letter for the main domain type
- **Location**: crates/overlord/src/merge/pass.rs: tell (112-228), pr_now (63), read_facts (230), 42 `t.` field reads; merge/ci_red.rs (deferred: held PR) 170/270/290; merge/callable.rs:136; merge/sequenced.rs:260
- **Evidence**: merge/pass.rs fn tell(s, t: &Slot, settled, carried: bool, train: &[i64]) rebinds `train` as a `String` (line ~140 `let train = if train.is_empty() {String::new()} ...`) and `carried` as a `Slot` inside the `for n in train` loop while the bool `carried` is used again in the HeadMoved arm; `slot` is a label String while elsewhere `slot: &Slot` (88 uses vs `t: &Slot` in 9, all in merge/). The closure is named `orchestrator` beside `orchestrator_name`/`tell_orchestrator`.
- **Verification**: merge/pass.rs:112-228 has `tell(s, t: &Slot, ..., carried: bool, train: &[i64])`. The Merged arm rebinds `train` as a String (~:134), and the Closed arm's loop rebinds `carried` as a Slot (~:162), while the bool is read in the HeadMoved arm (:200). `slot` is a label String (:115). The shadowing is arm-local, so nothing goes wrong, but readers must track it. Renames and splitting the arms preserve behaviour and log order.
- **Impact**: In a 114-line match the reader must track which of three meanings `train`, `carried`, `slot` has at each line.
- **Refactor direction**: Rename the slot parameter to `slot`, the label to `label`, the rendered text to `carried_note`/`again`, and the loop slot to `carried_slot`; split the arms into `tell_merged/tell_closed/tell_expired/tell_head_moved`.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r4-clarity-orch-9` — Long procedural function with interleaved concerns

- **Category**: Code clarity
- **Pattern**: Long procedural function with interleaved concerns
- **Location**: crates/overlord/src/merge/attach.rs:293-456 attach_pr (164 lines); rpc/agent_commands.rs:159 parse (126 lines)
- **Evidence**: attach_pr: five auth/read calls, adopt, spawn_blocking ownership check, state check, title check, recording, train declaration, reviewer, review request and notices in one body with `let (db, exec, key, now) = (c.db, c.exec, c.key, c.now)` re-destructuring and renamed clones (`slug`, `repo`, `slot_no`); the head comment is a 5-line summary of the steps.
- **Verification**: attach_pr (merge/attach.rs:293-456) is about 164 lines and opens with a re-destructure and cloned values, but its steps run in sequence and each has a comment: refusals, then one locked write block (lines 370-412), then the notices (lines 413-455). The side-effect order is therefore visible, not only implicit. AgentCommand::parse (rpc/agent_commands.rs:159-285) is a flat one-arm-per-type match with no interleaved concerns, so that half of the finding is overstated. Extracting check/record/tell helpers from attach_pr is feasible as long as the order of awaits, writes and tracing messages stays the same.
- **Impact**: Hard to see which refusal precedes which write; the order of side effects (record before notice) is only implicit.
- **Refactor direction**: Extract `check_attachable` (refusals, read-only) and `record_attached` (writes) and `tell_attached`; keep attach_pr as the 10-line sequence.
- **Severity & priority**: Low · priority 25 · confidence 0.6
- **Status**: fixed (attach_pr half); AgentCommand::parse declined: not overstated-only, flat match, other package

### `r4-clarity-rustlib-5` — Cryptic / non-idiomatic identifiers

- **Category**: Code clarity
- **Pattern**: Cryptic / non-idiomatic identifiers
- **Location**: overlord-core/src/prompt_doc.rs:~190-205 (PromptDocError::{EmptyText,TagLine}.where_ and 23 uses of `where_`); overlord-core/src/state.rs:300-345 (regex groups `y`,`mo`,`d`,`h`,`mi`,`s`,`g`)
- **Evidence**: A field named `where_` (trailing underscore to dodge the keyword) holds the name of a prompt part ('rule', 'header'); parse_ts reads `field("mi")` and `field("mo")`, and the capture set is bound to `g`.
- **Verification**: prompt_doc.rs:217-353 uses a `where_` field/parameter naming a prompt part; state.rs:300 regex groups y/mo/d/h/mi/s and `let g` at state.rs:306, read via field("mo")/field("mi") at :323,:326. Renames are local and do not change Display text (the format strings print the value, not the name).
- **Impact**: Readers must infer that `where_` is a label and `mi`/`mo` are minute/month; the escape-by-underscore is a signal the name is wrong.
- **Refactor direction**: Rename `where_` to `part` (or `location`) and the regex groups to `year`,`month`,`day`,`hour`,`minute`,`second`, `captures` for `g`.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r4-clarity-web-5` — Inline pluralisation duplicated with divergent mechanisms

- **Category**: Code clarity
- **Pattern**: Inline pluralisation duplicated with divergent mechanisms
- **Location**: web/src/features/processes/ProcessesPage.tsx:206,262; web/src/features/schedules/SchedulesPage.tsx:58; web/src/features/brief/QuestionBand.tsx:231; web/src/features/sessions/TicketHistory.tsx:423; web/src/features/settings/controls/PromptControl.tsx:65; web/src/features/workspace/Alerts.tsx:194; web/src/features/inbox/Glance.tsx:26
- **Evidence**: At least seven `n === 1 ? "x" : "xs"` ternaries, while inbox/InboxPage.tsx:192 and roles/RolesPage.tsx:95 use word(vocab, key, { count }) for the same table `noun` prop. Two ways to pluralise a counted noun in one codebase.
- **Verification**: Inline n === 1 ternaries exist at ProcessesPage.tsx:206,262, SchedulesPage.tsx:58 and Glance.tsx:26. Other pages use word(vocab, ..., {count}). A plain plural helper preserves the text. Moving these nouns into vocab could change wording if the vocab entries differ, so the safe option is the plural helper.
- **Impact**: Terms that are in the vocab system (todo, special-roles) are renameable; process/schedule/entry are not, so the vocabulary is inconsistent and each ternary must be edited by hand.
- **Refactor direction**: Route the counted nouns through one helper (word(vocab, …, {count}) or a plain `plural(n, one, many)` in lib) and use it at all sites.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: partly fixed: sites outside my files left

### `r4-complex-api-3` — Single method with several concerns and a 5-way status match

- **Category**: Appropriate complexity
- **Pattern**: Single method with several concerns and a 5-way status match
- **Location**: crates/overlord/src/api/gate.rs: Guard::run (l.303-~378, ~76 lines)
- **Evidence**: Combines body cap, optional-audit early return, path-param extraction, 5-arm Target match (one buffers the whole body), the Blocked refusal audit, the 413 passthrough, and a 6-arm Outcome->audit-row match. Early returns at 6 points; closure `row` captures 4 variables.
- **Verification**: `Guard::run` at crates/overlord/src/api/gate.rs:303-378 mixes target resolution with classifying the outcome into an audit row (the match at l.~364-370). Extracting a pure entry_for function is a safe refactor and makes that mapping testable on its own. The severity is already Low.
- **Impact**: Mixed concerns (target resolution vs outcome classification) cannot be unit-tested without a full request pipeline.
- **Refactor direction**: Extract `resolve_target(what.target, &mut parts, body) -> Result<(String, Body), Response>` and a pure `entry_for(outcome, status, row) -> Option<AuditEntry>`; both become directly testable.
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: fixed

### `r4-complex-api-7` — Long async fn with multiple lock-scoped phases and early-out error paths

- **Category**: Appropriate complexity
- **Pattern**: Long async fn with multiple lock-scoped phases and early-out error paths
- **Location**: crates/overlord/src/rpc/supervisor/mod.rs: watch (l.1302-~1408, 107 lines); rpc/supervisor/child.rs: handshake_steps (l.695-~775, 81 lines)
- **Evidence**: watch: four separate `self.lock()` regions, 3 re-validations of `entry.id == entry_id` (`.filter(|e| e.id == entry_id ...)`), a conditional request, an error-cleanup branch, and replay assembly; handshake_steps repeats the same `lock(...).entries.get_mut(session).filter(|e| e.id == entry_id)` shape 3 times and does select/timeout, negotiate, filter request, get_state, interrupted-turn detection and ready marking in one body.
- **Verification**: `watch` at crates/overlord/src/rpc/supervisor/mod.rs:1302-1408 is long and has three lock phases. Its re-checks are not one duplicated predicate: l.1316 checks ready and child, l.1359 checks id, tail_id and tail, l.1379 checks id alone. handshake_steps differs the same way (child.rs l.709, 739, 760, where 760 also requires a child). A with_entry helper would still need a predicate passed at each call, so the duplication claim is overstated and the stale-write risk is speculative, with no failing path traced. Splitting into named phases is still a safe readability gain.
- **Impact**: The 'entry still the same generation' check is duplicated by hand at each phase; a missed filter is a silent stale-write bug.
- **Refactor direction**: Add `fn with_entry<R>(&self, session, entry_id, f: impl FnOnce(&mut Entry)->R) -> Option<R>` and split each fn into named phases (join_tail / enable_filter / replay; await_ready / sync_state / mark_ready).
- **Severity & priority**: Low · priority 25 · confidence 0.6
- **Status**: deferred: own ticket

### `r4-complex-api-9` — Large match returning long literal strings

- **Category**: Appropriate complexity
- **Pattern**: Large match returning long literal strings
- **Location**: crates/overlord/src/guard/session.rs: rule_text (l.312-~388, 76 lines)
- **Evidence**: One match over ~20 Rule variants; strings up to ~900 chars inline with `.to_owned()` after each; logic arms (OverlordTool, VaultHabit, default fallthrough with nested if/else-if on `told`/Rule) mixed with static text; `GitConfigInjected` and `OrchestratorPush` literals are single lines >700 chars.
- **Verification**: guard/session.rs:312-388 `rule_text` is one match over about 20 rules. Most arms are long `.to_owned()` literals; `GitConfigInjected` (l.356) and `OrchestratorPush` are each a single very long line. Only `VaultHabit`, `OverlordTool` and the fallthrough are computed. Moving the static texts to consts changes no output, though the gain is mostly readability.
- **Impact**: Prose edits and logic share one function; static prose is not reviewable in diffs.
- **Refactor direction**: Move static texts to `const &str` per rule (or a `fn static_text(rule) -> Option<&'static str>`), keeping only the three computed arms and the fallthrough in rule_text.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: fixed

### `r4-complex-daemon-8` — Long fn assembling a string via 20+ push calls with nested Option/map_or_else closures

- **Category**: Appropriate complexity
- **Pattern**: Long fn assembling a string via 20+ push calls with nested Option/map_or_else closures
- **Location**: crates/overlord/src/supervisor/stagnation.rs: body (lines 407-498)
- **Evidence**: 92 lines, 4 `if let` blocks (hung/run, retry, stale), a nested `match run.busy_at_s`, a nested `if run.tail.is_empty()`, and 6 `map_or_else(String::new, |t| format!("(timeout_s {t})"))` closures duplicating the same timeout suffix formatting at lines ~416, ~452 (twice with different wording).
- **Verification**: body() at crates/overlord/src/supervisor/stagnation.rs:407-498 is 92 lines with the in-flight, retry and stale sections inline. The timeout suffix is formatted at 420 and 466 as " (timeout_s {t})" and at 475 as " with timeout_s {t}", so the wording has drifted as claimed. The reviewer overstated the count: there are 3 if-let blocks and 3 timeout-suffix sites, not 4 and 6. Refactor only, not a bug.
- **Impact**: The notice text is spread over multiple conditionals; the duplicated timeout formatter drifts (one says " (timeout_s N)", the other " with timeout_s N").
- **Refactor direction**: Extract `in_flight_lines(run, now)`, `retry_line(retry)`, `stale_line(stale, now)` returning Vec<String>/Option<String>, plus a `timeout_note(Option<f64>, prefix)` helper; `body` concatenates.
- **Severity & priority**: Low · priority 25 · confidence 0.9
- **Status**: fixed

### `r4-complex-daemon-11` — Long async method with 6 early-return error paths and a lock-scoped block

- **Category**: Appropriate complexity
- **Pattern**: Long async method with 6 early-return error paths and a lock-scoped block
- **Location**: crates/overlord/src/mesh_bridge.rs: MeshBridge::deliver (lines 399-485)
- **Evidence**: 87 lines; 9 `return failed(..)` exits; lock scoping with a 24-line inner block that checks proxy liveness, removes, creates a MeshPeer, joins and then re-looks up the proxy; two separate `lock(&pending).remove(&id)` cleanups on different error paths plus `closed.store(true)` on a third; a three-arm `match timeout(rx)`. Phases: peer lookup, proxy acquire, frame build/send, wait for receipt.
- **Verification**: MeshBridge::deliver at crates/overlord/src/mesh_bridge.rs:399-485 has about 8 return-failed exits, not 9 as the reviewer said. The pending-map cleanup lock(&pending).remove(&id) appears at 436-ish (closed check), the write_line error path and the timeout path, so three sites as claimed. Every insert is removed on these error paths, so there is no leak today; the RAII guard would only make future paths safer. Refactor, not a bug.
- **Impact**: The pending-map cleanup is repeated at 3 sites (lines ~436, ~446, ~459) and is easy to miss when adding a path (a leaked oneshot sender).
- **Refactor direction**: Extract `ensure_proxy(&self,&irc)->Result<ProxyHandles,String>` and a small RAII guard (`PendingEntry`) that removes `id` from `pending` on drop; deliver becomes lookup, ensure_proxy, send, await receipt.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r4-complex-node-4` — Long async main function with several abstraction levels

- **Category**: Appropriate complexity
- **Pattern**: Long async main function with several abstraction levels
- **Location**: crates/overlord/src/node/run.rs:151-310 main
- **Evidence**: 160 lines: TLS provider install, state dir, rollback marker, readiness, models.yml sync, follow construction, probes, relay, select over signals/restart, teardown ordering.
- **Verification**: node main (crates/overlord/src/node/run.rs:151-311) is about 160 lines, but it is mostly a linear wiring sequence; its teardown order (close_all before hosting.close, 304-307) is documented inline. Its branching is modest, so the rubric's CC>15 bar for medium is not clearly met. Extracting a shutdown helper that keeps the same order is feasible.
- **Impact**: Start/stop ordering invariants (rollback marker settle, vault close_all before hosting.close) live in one body and are hard to test.
- **Refactor direction**: Extract start_follow(), spawn_background(), and shutdown(Running) so main reads as start -> serve -> shutdown.
- **Severity & priority**: Low · priority 25 · confidence 0.7
- **Status**: declined: finding itself says mostly linear wiring; teardown order is documented inline.

### `r4-complex-orch-7` — Long function with repeated refusal construction

- **Category**: Appropriate complexity
- **Pattern**: Long function with repeated refusal construction
- **Location**: crates/overlord/src/rpc/remote.rs:209-297 RemoteBackend::start
- **Evidence**: 88 lines inside Box::pin(async move): 4 refusal early-returns each formatting a message, one with nested closure + 3-arm match on NodeUpgradeState inside format! args (depth 5), then restore mapping, spec rebuild with struct update, call, and Refused cleanup.
- **Verification**: rpc/remote.rs:210-297 start does hold 4 refusal guards (:214, :220, :227-252, :253-264), one of them a 3-arm NodeUpgradeState match nested inside format! args (:240-250), then the spec rewrite and the spawn call. The body is mostly linear (cyclomatic ~12, below the >15 medium threshold), so it is downgraded to low. Extracting refuse_unless_startable and upgrade_progress keeps the exact refusal text. Not a bug.
- **Impact**: The 'may this node take a session' policy is untestable without a live link set; nested match in format! hides logic.
- **Refactor direction**: Extract `refuse_unless_startable(&placed, live) -> Result<(), Error>` with `upgrade_progress(&NodeUpgrade) -> String`, and `remote_spec(spec, &placed)` for the spec rewrite.
- **Severity & priority**: Low · priority 25 · confidence 0.7
- **Status**: fixed

### `r4-complex-orch-9` — Long function with repetitive session-row building

- **Category**: Appropriate complexity
- **Pattern**: Long function with repetitive session-row building
- **Location**: crates/overlord/src/swarm/status.rs:546-650 status
- **Evidence**: 105 lines; three loops each building a different StatusSession variant from near-identical field copies (name, profile, instance, pane, home, view), awaits `view(s, ..)` inside each loop, plus 12 independent section reads inline; ~15 decision points.
- **Verification**: status in crates/overlord/src/swarm/status.rs:546-650 has three loops (workers at about 555, standing at about 575, reviewers at about 600) that each build a StatusSession variant from field copies (name, profile, instance, pane, home). Each loop awaits view(s, ...) per row, which serialises host reads as the finding says. The function is about 105 lines and composes its sections inline. Extracting worker_sessions, standing_sessions_view and reviewer_sessions keeps the same await order, so it is behaviour-preserving. Low severity, no failing path.
- **Impact**: New field on a session kind requires editing three struct literals; the sequential `.await` per pane serialises host reads.
- **Refactor direction**: Extract `worker_sessions`, `standing_sessions_view`, `reviewer_sessions` fns returning Vec<StatusSession>; status only composes them.
- **Severity & priority**: Low · priority 25 · confidence 0.9
- **Status**: fixed

### `r4-complex-orch-11` — Long async function mixing read, decide and act

- **Category**: Appropriate complexity
- **Pattern**: Long async function mixing read, decide and act
- **Location**: crates/overlord/src/merge/land.rs:823-925 land
- **Evidence**: 102 lines, ~14 decision points: read inputs, auth, spawn_blocking closure with 2 nested ifs (lines 846-863), head-moved guard, CI cover, a locked block that conditionally reads review state (`renumbered_head`) returning a 4-tuple, LandFacts construction with 10 fields, 7-arm dispatch.
- **Verification**: land in crates/overlord/src/merge/land.rs:823-925 is about 100 lines. It reads the land inputs, runs repo_auth, then a spawn_blocking closure that reads the view and conditionally calls behind_by, then a DB block that returns a 4-tuple (facts_read, admin_allowed, renumber_asked_at, renumber_review), then builds a 10-field LandFacts and dispatches over 7 LandStep arms. Overstatement: the closure has one if/else, not two nested ifs. Extracting read_land_view and a struct for the 4-tuple keeps the same read-decide-dispatch order, so it is behaviour-preserving. merge/** is not off-limits. Low severity, no failing path.
- **Impact**: Reading the GitHub view, gathering DB facts and dispatching are interleaved, so decide() inputs cannot be assembled without a Swarm.
- **Refactor direction**: Extract `read_land_view` (auth + spawn_blocking), `gather_db_facts` (the 4-tuple as a struct) and leave land as read → decide → dispatch.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r4-design-rustlib-4` — Duplicated logic (DRY): two option_value parsers with the same name in the guard

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): two option_value parsers with the same name in the guard
- **Location**: crates/overlord-core/src/guard/argv.rs::option_value (l.80-89, used by guard/rules/overlord.rs l.24-59); crates/overlord-core/src/guard/rules/programs.rs::option_value (l.831-~870, used l.905, 999, 1008, 1097, 1100)
- **Evidence**: Both read 'the last occurrence of --name value / --name=value'. argv.rs takes one long name; programs.rs takes several names and additionally reads getopt short clusters (-cTEXT, -qc TEXT). The names are identical, so which semantics a guard rule gets depends on which module it imports. This pair was the round-3 high finding r3-design-rustlib-1; the drift on last-occurrence is fixed but the two implementations remain.
- **Verification**: Two different functions named option_value exist: crates/overlord-core/src/guard/argv.rs:80 (one name, found with rposition) and crates/overlord-core/src/guard/rules/programs.rs:831 (several names, a forward getopt scan that treats a value word as the option's own, plus short clusters). The suggested merge is not behaviour-preserving on edge inputs. For example, argv ["--slug","--slug=b"] gives "b" from argv.rs but "--slug=b" from programs.rs, and the doc at programs.rs:827-830 states that skipping value words is intended. A safe fix renames them apart, or shares only the code where the semantics really are the same; unifying the semantics would be a behaviour change.
- **Impact**: A later fix to option parsing (e.g. `--` end-of-options, which neither handles) must be made twice; a rule author picking the wrong helper silently misses short-option spellings.
- **Refactor direction**: Keep the programs.rs implementation in guard/argv.rs as the single option_value(args, &[names]) and make the overlord.rs call sites pass a one-element slice; behaviour on long-only names is identical.
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: partly fixed: renamed apart, not unified (unifying changes edge results, e.g. ["--slug","--slug=b"])

### `r4-state-node-2` — Two-phase initialisation via set-once OnceLock, late binding silently ignored

- **Category**: State management
- **Pattern**: Two-phase initialisation via set-once OnceLock, late binding silently ignored
- **Location**: crates/overlord/src/node/session.rs: NodeSessions.{vault,follow,mesh_relay} + set_vault/set_follow/set_mesh_relay (l.152-227); node/run.rs l.214-219 (Arc<OnceLock<Arc<NodeSessions>>>)
- **Evidence**: Three collaborators are OnceLocks filled after construction; each setter does `let _ = self.x.set(..)` so a second call is dropped without trace. Consumers (session.rs l.317, 347, 366) branch on `get()` being None: vault frames get a 'this node holds no vault' refusal, upgrade/mesh frames are handled differently, so a missed or misordered wiring step is indistinguishable from 'this node has none'. run.rs additionally threads `Arc<OnceLock<Arc<NodeSessions>>>` into closures to break a construction cycle.
- **Verification**: The three OnceLock setters exist (session.rs:215-228, each doing let _ = x.set) and their consumers branch on get() (session.rs:317, 366). In production, follow, mesh_relay and node_vault are all built without the node and set at run.rs:287-289, before hosting.resume and serve. So the late binding is not needed and no frame can reach an unset field: the misrouting the finding warns about cannot happen today. The cost is comprehension, not runtime, so medium is overstated. The fix is to pass Option<Arc<..>> into NodeSessions::new and update its callers, including tests; the runtime-sessions OnceLock in run.rs:214 breaks a real cycle and should stay.
- **Impact**: Frame routing depends on init order that the types do not enforce; a wiring regression would present as runtime refusals rather than a compile error. Hidden cycle sessions<->vault/follow.
- **Refactor direction**: Construct NodeSessions with its optional collaborators (Option<Arc<..>> decided at build time) or build the dependents first and give them a narrow trait/handle for the 'running sessions' query instead of the OnceLock cycle; at minimum make setters assert or log on a second set.
- **Severity & priority**: Low · priority 25 · confidence 0.7
- **Status**: fixed

### `r4-state-web-2` — Duplicated module-level once-guard for start-up side effects

- **Category**: State management
- **Pattern**: Duplicated module-level once-guard for start-up side effects
- **Location**: web/src/features/theme/colourTheme.ts `let started` (line 101) + its start function; web/src/features/reading/reading.ts `let started` (line 63) + startReading
- **Evidence**: Both modules keep a mutable module-level `started` flag assigned after initialisation, and both start functions repeat the same sequence: guard on started, apply the stored value to document.documentElement, subscribe to the storedSetting, call followOtherTabs(). The flag is never reset, so tests that exercise start twice share it across cases.
- **Verification**: Confirmed: colourTheme.ts:101-118 and reading.ts:63-82 each keep a module-level `let started` guard and repeat guard → apply → subscribe → followOtherTabs. The remaining steps differ (a MutationObserver on the class attribute vs a visibilitychange listener), so only the guard, subscribe and followOtherTabs can be shared. The duplication is small; a startOnce helper that keeps call order is behaviour-preserving.
- **Impact**: The same start-once lifecycle is written twice with mutable globals; a change to how settings start (e.g. teardown for tests, or a third setting) has to be repeated in each copy.
- **Refactor direction**: Give storedSetting a `drawOn(root, apply)` (or a small `startOnce` helper) that owns the guard, the subscribe and followOtherTabs, and returns an unsubscribe; colourTheme and reading call it with their apply functions.
- **Severity & priority**: Low · priority 25 · confidence 0.9
- **Status**: fixed

### `r4-arch-node-7` — Misplaced shared constant (central depends on node-side module for its own release)

- **Category**: Architecture coherence
- **Pattern**: Misplaced shared constant (central depends on node-side module for its own release)
- **Location**: crates/overlord/src/node/follow.rs:45 RELEASE; crates/overlord/src/node/link.rs:307
- **Evidence**: follow.rs ('A node follows its central's release', node side) defines `pub const RELEASE = env!("CARGO_PKG_VERSION")`; the central's Links::new takes its own release from super::follow::RELEASE. The same build version is written separately as env!("CARGO_PKG_VERSION") in api/routes/mcp.rs:204, api/routes/plugins.rs:282, mesh.rs:296, telemetry/mcp_analytics.rs:42, telemetry/otel.rs:567.
- **Verification**: node/follow.rs:45 defines RELEASE = env!(CARGO_PKG_VERSION) and central Links::new uses super::follow::RELEASE (link.rs:307); the same value is spelled inline at api/routes/mcp.rs:204, api/routes/plugins.rs:282, mesh.rs:296 (plus telemetry sites cited). A single crate-level constant in the overlord crate is feasible; note it must stay in the overlord crate (not overlord_core) so env!(CARGO_PKG_VERSION) yields the same package version.
- **Impact**: 'The release this binary is' has six spellings and its named one lives in a node-side upgrade module, so the central's link depends on node self-upgrade code for a build fact.
- **Refactor direction**: Define the running release once in a crate-level place (e.g. overlord_core::version or crate::build::RELEASE) and use it from follow.rs, link.rs and the five other sites.
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: partly fixed: central/node uses done; five foreign sites left

### `r4-complex-api-5` — Function that spawns four tasks via nested closures

- **Category**: Appropriate complexity
- **Pattern**: Function that spawns four tasks via nested closures
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: wire (l.543-~636, 93 lines)
- **Evidence**: Four `tokio::spawn` bodies inlined (stdin writer, stdout frame loop with 3-level match: line -> decode -> frame, stderr ring, exit waiter); per-task cloned `name`/`sup`/`log` variables (stderr_name, name x3). Nesting reaches 6 inside the reader loop. 18 branch points.
- **Verification**: `wire` at crates/overlord/src/rpc/supervisor/child.rs:543-636 spawns four tasks inline, and the name and log variables are cloned separately for each task (l.~561-577). Turning each task into an async fn is a behaviour-preserving readability gain. The severity stays Low.
- **Impact**: Each task's behaviour cannot be read or tested in isolation; the many name/log clones obscure which captures each task uses.
- **Refactor direction**: Make each task an `async fn` (`pump_stdin`, `read_frames`, `collect_stderr`, `await_exit`) and have wire only spawn them.
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: fixed

### `r4-complex-rustlib-11` — Long escape decoder, ~38 branches

- **Category**: Appropriate complexity
- **Pattern**: Long escape decoder, ~38 branches
- **Location**: crates/overlord-core/src/guard/shell.rs:1474 ansi_c
- **Evidence**: 81 logic lines, ~38 branch points in a single char loop with a nested `push` closure fn, an `unreadable` flag and manual index `i` mutation inside match arms (`digits(s, &mut i, ...)`).
- **Verification**: ansi_c at crates/overlord-core/src/guard/shell.rs:1474-1553 is one char loop with index i mutated inside arms via digits(&s, &mut i, ..) (L1505,1510,1514) and the \c arm (L1524-1536), plus an unreadable flag; `push` is a nested fn rather than a closure (L1475). Construct exists; a struct-per-escape-family refactor is feasible but the function is cohesive and well-commented, so priority is low.
- **Impact**: Index-mutating match arms make each escape hard to reason about independently.
- **Refactor direction**: Move to a small `AnsiC{bytes, i, unreadable}` struct with one method per escape family (octal, hex, unicode, control), looped by decode().
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: declined: ansi_c is one cohesive, commented decoder in the guard's parser; the verifier rates it low, and a struct rewrite risks byte-identical guard verdicts for no behavioural gain.

### `r4-complex-web-8` — High parameter count

- **Category**: Appropriate complexity
- **Pattern**: High parameter count
- **Location**: web/src/features/chat/EventLine.tsx EventLine Props (lines 51-205)
- **Evidence**: 16 props, 5 of them boolean flags (mono, defaultOpen, detailInBody, wraps, findable). Together they produce derived states (opens, drawn, wrapped) that the 155-line body branches on ~31 times.
- **Verification**: EventLine's Props type (web/src/features/chat/EventLine.tsx:10-43) declares 16 props, 5 of them boolean flags (mono, defaultOpen, detailInBody, wraps, findable), and EventLine destructures them at lines 51-68. Per the docs at 29-42, openKey, defaultOpen, detailInBody and findable only mean something when body is set, so the combinations are implicit. Grouping them into an optional expand object is a behaviour-preserving refactor. It touches the callers Group, IrcLine, Message, Thinking and ToolCall plus EventLine.test.tsx, none of them off-limits. Not a bug; the 'branches ~31 times' count was not verified.
- **Impact**: Each boolean doubles the render paths, and callers have to know which flag combinations make sense (e.g. findable without body does nothing).
- **Refactor direction**: Group the expansion props into one `expand?: { body, openKey, defaultOpen, detailInBody, findable }` object (absent = static line) and keep `wraps` separate. Behaviour stays the same.
- **Severity & priority**: Low · priority 22 · confidence 0.85
- **Status**: declined: same churn as tooling-2 (5 callers + tests + stories); no behaviour gain.

### `r4-state-rustlib-5` — Thread-local ambient state instead of a passed parser context

- **Category**: State management
- **Pattern**: Thread-local ambient state instead of a passed parser context
- **Location**: crates/overlord-core/src/guard/shell.rs BUDGET (l.249-252), tick, clock, deeper, room, parse_nested (l.331-400)
- **Evidence**: The parse budget (steps, deadline, depth) is a `thread_local! RefCell<Option<Budget>>` installed on the guard-parse thread and read and mutated by five parameterless free functions called throughout `read`. `tick()`, `clock()` and `room()` return Ok when no budget is installed.
- **Verification**: BUDGET is a thread-local, and tick, clock, deeper and room return Ok when no budget is installed (crates/overlord-core/src/guard/shell.rs:249-400). read and parse_nested are private (shell.rs:331,431), and their only entry is parse, which always installs a budget on the guard-parse thread (shell.rs:307-313). So no production path parses without limits today; the fail-open is a latent hazard, not a reachable bug. Making a missing budget an error never changes today's outputs, so it is a safe hardening.
- **Impact**: Whether a nested parse is bounded depends on which thread it runs on, not on any argument. If `read`/`parse_nested` is ever reached outside the spawned parse thread, the step, time and depth limits silently stop applying, so the guard fails open on adversarial input instead of failing closed.
- **Refactor direction**: Thread a `&mut Budget` (or a small `Reader { budget }` struct whose methods are read/parse_nested/tick) through the reader so limits are explicit. If brush-parser callbacks prevent that, make the absence of a budget an error in tick/room/clock rather than Ok.
- **Severity & priority**: Low · priority 22 · confidence 0.6
- **Status**: fixed

### `r4-arch-orch-3` — Misplaced ownership: crate-wide GitHub auth/repo-read helpers owned by the attach feature module

- **Category**: Architecture coherence
- **Pattern**: Misplaced ownership: crate-wide GitHub auth/repo-read helpers owned by the attach feature module
- **Location**: crates/overlord/src/merge/attach.rs repo_auth:38-47, merge_auth:51-63, read_repo_now:67-81, read_now:134-150, squash_subject_required:154, not_conventional:170, queue_lines:187; importers ci_main/pass.rs:28, merge/{ci_red.rs:27, land.rs:41-43, pass.rs:21, post_merge.rs:20, sequenced.rs:23}, cli/merge.rs:24, swarm/pr_facts.rs:36
- **Evidence**: attach.rs's module doc scopes it to 'Attaching a pull request to a merge slot'. Yet repo_auth ('Who overlordd reads repo as') is imported by 6 other merge modules plus ci_main/pass.rs, and land.rs takes read_now, read_repo_now, repo_auth, squash_subject_required and not_conventional from it; swarm/pr_facts.rs imports AttachCtx and adopt_repo_name. None of these is about attaching.
- **Verification**: repo_auth from merge/attach.rs is imported by merge/{ci_red.rs:27, pass.rs:21, post_merge.rs:20, sequenced.rs:23}, land.rs:41 and ci_main/pass.rs:28, and swarm/pr_facts.rs:36 takes AttachCtx/adopt_repo_name, so the attach module owns crate-wide GitHub identity helpers. The fix re-points imports, but merge/ci_red.rs is off-limits, so the move cannot be completed without a shim or touching a held file.
- **Impact**: Seven unrelated subsystems (land, CI-red, CI main, sequenced, post-merge, PR facts) depend on the attach feature; a change to attach drags them into review, and a reader looking for how overlordd picks its GitHub identity will not look in attach.rs.
- **Refactor direction**: Move repo_auth/merge_auth/read_repo_now/read_now into merge/gh.rs (or merge/github_auth.rs), and squash_subject_required/not_conventional into merge/policy.rs; re-point imports. No behaviour change.
- **Severity & priority**: Low · priority 20 · confidence 0.8
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-arch-web-5` — Chat feature is a high fan-out hub reaching into 12 sibling features

- **Category**: Architecture coherence
- **Pattern**: Chat feature is a high fan-out hub reaching into 12 sibling features
- **Location**: web/src/features/chat (AskCard.tsx:11-12, ChatHead.tsx:8-9, Cited.tsx:19, Composer.tsx:28-30, ComposerParts.tsx:5, OwnerAsks.tsx:7-9, SessionChat.tsx:14-16, StateChip.tsx:14-15, Stopped.tsx:10-11, TicketCard.tsx:32, Transcript.tsx:23-24)
- **Evidence**: Non-test imports from chat into other features: asks (6 imports incl. AskControl/AskDialog internals and controlIn), dock (3), reading (3), sessions (3: NodeBadge, StatusBadge), usage (2: ContextMeter, CompactDialog), terminal (2), artifacts, cats, notify (WorkSlot), table (TableEmpty), upgrade (UpgradeDialog in TicketCard), workspace (Stopped imports AskMain from workspace/Alerts). Reverse edges: shell/Footer.tsx:45 and pwa.ts:15 import features/chat/drafts, routes import SessionChat. chat also deep-imports other features' internals (asks/AskDialog's controlIn helper, workspace/Alerts AskMain) rather than a public surface.
- **Verification**: Chat does import 12 sibling features, including internals such as asks/AskDialog controlIn (AskCard.tsx:12) and workspace/Alerts AskMain (Stopped.tsx:11). Direct feature-to-feature imports are common in this codebase, so this is high fan-out without a measured duplication or complexity cost, hence low. The suggested moves (NodeBadge, TableEmpty, WorkSlot) touch the off-limits files SessionChat.tsx, Transcript.tsx, Stopped.tsx and notify/WorkSlot.tsx.
- **Impact**: The page that most features change (the chat) cannot be changed or storied without 12 sibling features loading; presentational pieces shared with other pages (NodeBadge, StatusBadge, TableEmpty, ContextGauge) live in the feature that happens to have first needed them, so ownership is unclear.
- **Refactor direction**: Move pieces used by several features (sessions/NodeBadge+StatusBadge, table/TableEmpty, asks controlIn) to components/ or the core package; pass chat's cross-feature slots (WorkSlot, CatFloor, ContextGauge) in from the route/shell as props or context the way HeaderEdgeContext does, keeping only deliberate dependencies on asks and dock.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-arch-web-6` — Transport logic (WebSocket lifecycle, reconnect/backoff) inside view components, beside a platform adapter that owns EventSource

- **Category**: Architecture coherence
- **Pattern**: Transport logic (WebSocket lifecycle, reconnect/backoff) inside view components, beside a platform adapter that owns EventSource
- **Location**: web/src/features/terminal/TerminalView.tsx:95-140 (connect closure, `tries` backoff, new WebSocket at 108); web/src/features/browser/BrowserLiveView.tsx:153-175 (new WebSocket at 156); web/src/platform.ts:22-35 (EventSource adapter)
- **Evidence**: platform.ts is the single adapter for SSE (openEventSource behind ApiPlatform.openEventStream), but the two other realtime channels are opened with raw `new WebSocket(socketUrl(webPlatform.baseUrl, window.location.href, ...))` directly inside useEffect bodies of the terminal and browser views, each with its own onopen/onclose/onmessage handling and (terminal) its own retry counter mutated across closures.
- **Verification**: TerminalView.tsx:107-139 and BrowserLiveView.tsx:155-181 each construct new WebSocket(socketUrl(webPlatform.baseUrl, ...)) inside an effect, and only the terminal retries with a backoff (tries, retryDelay). The two channels have different close semantics (verdictOf versus a 'gone' message), so the shared code is small and this is low. Extracting an openSocket helper that keeps each view's handlers preserves behaviour.
- **Impact**: Reconnect, auth-failure and visibility handling cannot be shared or tested without rendering xterm/the live view; the two views already duplicate socketUrl/baseUrl wiring and will drift on backoff policy.
- **Refactor direction**: Add an `openSocket` capability (url path, binary type, handlers, backoff) next to openEventStream in ApiPlatform/webPlatform, or a lib/socket.ts hook, and have both views consume it; leave only rendering and frame decoding in the components.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: declined: small shared part, files outside package

### `r4-clarity-node-7` — Cryptic names

- **Category**: Code clarity
- **Pattern**: Cryptic names
- **Location**: crates/overlord/src/upgrade/runtime.rs:114 must, :56 step, :91 bun_in, :298 bun_of; github_app/mod.rs:205-245 use_
- **Evidence**: `must` runs a command and refuses on a non-zero exit with its last lines; `bun_in(text)` parses pins.lock, `bun_of(tree, fallback)` resolves a tree's bun: two near-identical names for parse vs resolve. `use_: Use` (trailing underscore to dodge the keyword) carries the token's permission tier.
- **Verification**: upgrade/runtime.rs:91 bun_in (parse pins.lock) and :298 bun_of (resolve a tree's bun) differ by one preposition; :114 `must` is opaque; github_app/mod.rs:205-263 uses `use_` for the permission tier. Pure renames; runtime.rs and github_app/mod.rs are not off-limits.
- **Impact**: Names do not reveal the operation; bun_in/bun_of differ by one preposition for different inputs and outputs.
- **Refactor direction**: must -> run_step_or_refuse, bun_in -> bun_pin_from_lock, bun_of -> tree_bun, use_ -> permission_tier (type Use -> TokenUse).
- **Severity & priority**: Low · priority 20 · confidence 0.8
- **Status**: fixed

### `r4-clarity-orch-5` — Misleading / colliding names: same helper name, different semantics

- **Category**: Code clarity
- **Pattern**: Misleading / colliding names: same helper name, different semantics
- **Location**: crates/overlord/src/merge/slots/views.rs:114 `minutes(f64)->i64` (rounds), rpc/supervisor/hibernate.rs:356 `minutes(f64)->u64` (floors), merge/ladder.rs:185 `minutes_as_seconds`, merge/slots/transitions.rs:21 `minutes_to_seconds`, swarm/self_close.rs:65 inline `* 60.0`, sweeper/pass.rs:103 `minutes_to_seconds`, reviewer/requests.rs:515 `whole_minutes`
- **Evidence**: Two functions named `minutes(seconds: f64)` differ: `(seconds/60.0).round() as i64` vs `whole.as_secs()/60` (truncating) and clamp negatives differently; three separate minutes->seconds converters with different overflow handling (`minutes as f64`, `i32::try_from` refusal, `unwrap_or(i32::MAX)` inline in self_close.rs:65), each with its own clippy expect block.
- **Verification**: merge/slots/views.rs:114 `minutes` rounds, while rpc/supervisor/hibernate.rs:356 `minutes` floors and clamps. Separate minute-to-second converters exist at merge/ladder.rs:185, merge/slots/transitions.rs:21 (Result refusal), sweeper/pass.rs:103 and swarm/self_close.rs:65, each with different overflow handling. They serve different outputs (a slot line and a log line), so unifying the rounding would change printed figures. Only renaming, or sharing helpers with identical semantics, is behaviour-preserving; downgraded to low.
- **Impact**: The same name means rounding in one module and flooring in another, so a `N min` figure in plan lines and in hibernate logs can differ by one; the conversions are duplicated 4+ times.
- **Refactor direction**: One `minutes_to_seconds`/`seconds_to_whole_minutes` pair in a shared time module with a single stated rounding rule; delete the local copies.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: partly fixed: doc only

### `r4-clarity-orch-7` — Uninformative function name for a core derivation

- **Category**: Code clarity
- **Pattern**: Uninformative function name for a core derivation
- **Location**: crates/overlord/src/swarm/waiting_on.rs:277 `fn one`, 242 `waiting_on`, 163 `rows`
- **Evidence**: `fn one(db, key, t, row, facts, now)` is the 93-line priority chain that derives a ticket's waiting fact (11 early returns in a fixed order that doubles as WaitingKind's order); its name says nothing. `rows` and `questions` are likewise generic names for SQL readers.
- **Verification**: swarm/waiting_on.rs:277 `fn one(db, key, t, row, facts, now)` is the ~93-line chain of early returns (to :369) that derives a ticket's waiting fact, and its name says nothing about that. `rows` at :163 is likewise generic. Renaming is trivial and preserves behaviour.
- **Impact**: Call sites `one(db, key, t, row, &facts, now)` and stack traces read as nothing; the order dependency is only in a doc comment.
- **Refactor direction**: Rename to `waiting_fact_of_ticket` (and `rows` to `ticket_rows`), keep the doc on the order.
- **Severity & priority**: Low · priority 20 · confidence 0.9
- **Status**: fixed

### `r4-clarity-rustlib-6` — Same name for different concepts

- **Category**: Code clarity
- **Pattern**: Same name for different concepts
- **Location**: overlord-core/src/guard/rules/dispatch.rs:920 (read_names: variable names a `read` builtin assigns) vs overlord-core/src/template.rs:83 (read_names: placeholder names in a template body)
- **Evidence**: Two private fns `read_names` in one crate with unrelated meanings; beside them `read_builtin`, `read_takes_value`, `read_file` (Probe) and `read_pin` use `read_` for parse, shell `read` and file I/O alike.
- **Verification**: Two private `read_names` exist with unrelated meanings: guard/rules/dispatch.rs:920 (names a shell `read` assigns) and template.rs:83 (placeholder names in a template body). Private renames are trivially safe.
- **Impact**: Grepping `read_names` returns both and mislead; `read_` has three meanings.
- **Refactor direction**: Rename the dispatch one to `read_builtin_targets` and the template one to `placeholder_names`.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: fixed

### `r4-clarity-rustlib-7` — Long constant tables and a 'wrapper' predicate split by an unexplained boundary

- **Category**: Code clarity
- **Pattern**: Long constant tables and a 'wrapper' predicate split by an unexplained boundary
- **Location**: overlord-core/src/guard/rules/programs.rs:557 (is_wrapper), EXTRA_WRAPPERS (l.560-590), PLAIN_WRAPPERS, extra_wrapper (l.873, 144 lines)
- **Evidence**: is_wrapper ORs three sources (PLAIN_WRAPPERS, `runner(name)`, EXTRA_WRAPPERS); `EXTRA_WRAPPERS` is documented only as 'The wrappers extra_wrapper reads', so the name says 'extra' (an addition made later) and not which argument shape distinguishes it from a plain wrapper. Each wrapper's value-taking flags are separate consts (PARALLEL_VALUES, SYSTEMD_RUN_VALUES, ...) with no table tying a name to its const.
- **Verification**: programs.rs:557-558 is_wrapper ORs PLAIN_WRAPPERS, runner() and EXTRA_WRAPPERS; EXTRA_WRAPPERS (l.562) is documented only as 'The wrappers extra_wrapper reads', and per-wrapper *_VALUES consts (l.596-813) are tied to names only inside extra_wrapper (l.873). The split name is unclear; a rename plus better doc is safe, a full table refactor is feasible but larger and must keep match order.
- **Impact**: To add or audit a wrapper one must read 144 lines of extra_wrapper plus three lists to see which applies; the 'plain/extra' split is chronological, not semantic.
- **Refactor direction**: Replace the name-list/const pairs with one table of `(name, WrapperShape)` where WrapperShape holds the value flags and how the command is found; derive is_wrapper from it. Rename `extra_wrapper` after the shape it handles (e.g. `flagged_wrapper`).
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: fixed

### `r4-complex-daemon-2` — Very long imperative builder with order-by-insertion index arithmetic

- **Category**: Appropriate complexity
- **Pattern**: Very long imperative builder with order-by-insertion index arithmetic
- **Location**: crates/overlord/src/config/settings.rs: settings (lines 236-408)
- **Evidence**: 173-line fn; ~70 `rows.push(daemon(env,key,..)?)`/`rows.push(stored(..)?)` statements, 7 `for id in [..]` loops that differ only by whether they call `daemon` or `stored`, and three `rows.insert(models, ..)` calls that depend on index positions found by `position()` earlier in the function (the models insert order is reversed: node-url, key, url each inserted at the same index). Section placement depends on push order, repeated by section comments.
- **Verification**: settings at crates/overlord/src/config/settings.rs:236-408 is a long ordered push list with id-loops and three rows.insert(models, ..) at the same index in reverse (254-260). It has little branching and no duplication across places, so it does not meet the medium rubric; 'breaks silently' is overstated. A declarative table keeping exact order is feasible, but deriving placement from row.section alone would not preserve intra-section order.
- **Impact**: Adding a setting means finding the right spot in a 170-line list; the reverse-insert trick and position lookups break silently when rows are reordered. Rows are mixed with section ordering logic that `Section` already models.
- **Refactor direction**: Replace the push list by a declarative table `[(Source::Daemon|Stored, id)]` grouped by section, iterated once (`ids.iter().map(|(src,id)| match src {..})`), keeping the few computed rows (key_row, token_row, flag rows, slot rows) as explicit entries; derive placement from `row.section` instead of index inserts.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: fixed

### `r4-complex-daemon-3` — Long function with 4 states in one body (validate, check cache, install, link) and 8+ distinct error branches

- **Category**: Appropriate complexity
- **Pattern**: Long function with 4 states in one body (validate, check cache, install, link) and 8+ distinct error branches
- **Location**: crates/overlord/src/doctor/fix.rs: install_npm (lines 108-202)
- **Evidence**: 95 lines; 14 `?`/map_err/ok_or_else exits, a nested `if fresh { .. }` block of ~55 lines containing temp dir creation, two file writes, npm ci Call with 7 args, JSON parse of the installed package.json via a nested `.and_then` closure, version comparison, chmod and rename. Part of the validation (npm_project, link_target, checksum) precedes; the link/format tail follows.
- **Verification**: install_npm (crates/overlord/src/doctor/fix.rs:108-202) holds validation, a ~55-line `if fresh` install branch (134-190: tempdir, writes, npm ci, version check, chmod, rename) and linking. Splitting the fresh branch into its own fn with identical error strings is behaviour-preserving; impact is comprehension/testability only.
- **Impact**: Hard to unit-test the `npm ci` stage or the post-install verification separately; the `fresh` branch holds the whole install so the linking path can't be tested without faking `npm`.
- **Refactor direction**: Split into `verify_lock(pin, lock)`, `install_into_tools(pin, root, env, exec, manifest, lock) -> Result<PathBuf>` (the fresh branch, with `check_installed_version(work, pin)` as its own fn) and keep install_npm as validate -> maybe install -> link.
- **Severity & priority**: Low · priority 20 · confidence 0.8
- **Status**: fixed

### `r4-complex-daemon-5` — Function with 3 responsibilities and 3-way nesting; ticket/notify/state interleaved

- **Category**: Appropriate complexity
- **Pattern**: Function with 3 responsibilities and 3-way nesting; ticket/notify/state interleaved
- **Location**: crates/overlord/src/ci_main/pass.rs: act_on_failure (lines 229-306)
- **Evidence**: 78 lines, 4 params; path 1 (open ticket: build notice, tell session with warn on error, set_acted, return), path 2 (dispatch ticket; success returns from inside a `let why = match` arm), path 3 (compose main notice, tell_main, set_acted). The `return` inside the `Ok(())` arm of `let why = match ...` makes the control flow non-linear.
- **Verification**: act_on_failure (crates/overlord/src/ci_main/pass.rs:229-306) has three routes (open-ticket append 238-268, dispatch with a `return` inside the Ok arm of `let why = match` ~276-290, tell-main 291-305). Splitting into three helpers with the same set_acted calls and messages is behaviour-preserving; impact is readability only.
- **Impact**: Moderate: the three outcomes each record state with different `Acted` variants; early returns inside a value-producing match are easy to break when adding a fourth route.
- **Refactor direction**: Split into `append_to_open_ticket(..)`, `dispatch_new_ticket(..) -> Result<Result<CiOutcome,String>>` and `tell_main_no_ticket(..)`; act_on_failure becomes a three-step fallthrough.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: deferred: ci-main-restart-pending-lost

### `r4-complex-daemon-9` — Large transactional closure with 4 nested control levels

- **Category**: Appropriate complexity
- **Pattern**: Large transactional closure with 4 nested control levels
- **Location**: crates/overlord/src/secrets/self_service.rs: apply (lines 367-458)
- **Evidence**: 92 lines, 6 params, a closure inside `db.tx` of ~50 lines containing: grant query, refusal_for branch with record + conditional spend + `Ok::<_,Error>(Err(text))` (a Result<Result<..>> to smuggle a refusal out of the transaction), then an if-let-else with nested `if put == Added`. Outcome is double-wrapped and unwrapped at the end with `outcome.map_err(Error::refused)`.
- **Verification**: apply() at crates/overlord/src/secrets/self_service.rs:367-457 is 92 lines and takes 6 params. The db.tx closure returns Ok::<_,Error>(Err(text)) at 423 and Ok(Ok(applied)) at 455, and the result is unwrapped at 457 with outcome.map_err(Error::refused). The double Result is deliberate: the doc comment at 363-364 says a refusal must commit its audit row, so a named outcome enum is the correct refactor. Not a bug.
- **Impact**: The nested Result and tuple types ((scope,name), asker, `by`) obscure the invariant that a refusal must commit its audit row; tests need a DB for every branch.
- **Refactor direction**: Move the closure body into `fn apply_in_tx(conn, env, target, action, ts, asker, sealed) -> rusqlite/Error Result<Result<Applied,String>>` and add a named enum `TxOutcome::{Applied(Applied), Refused(String)}` instead of the nested Result; extract the unknown-secret refusal preamble into `refuse_unknown`.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: fixed

### `r4-complex-daemon-10` — Deep nesting inside an async boot pass (6 levels) mixing PR and todo reads

- **Category**: Appropriate complexity
- **Pattern**: Deep nesting inside an async boot pass (6 levels) mixing PR and todo reads
- **Location**: crates/overlord/src/pins_pass.rs: PinsPass::run (lines 70-113)
- **Evidence**: Inside Box::pin(async move{...}): for each workspace -> `if vigie` -> `for id in waiting` -> `match todo_closed` -> `Err` arm with tracing + `down = matches!(...)`; mutable flags `down` and `todos` live across workspaces; a 33-line closure body in one method; 7 indent levels (~32 spaces) at line 95-103.
- **Verification**: PinsPass::run at crates/overlord/src/pins_pass.rs:70-113 nests workspace, vigie, id and match loops with mutable down and todos flags across workspaces, as claimed. I traced the down flag: it is only set on Err and short-circuits the id loop, and no later Err can clear it within the same workspace, so it does not misbehave. The finding is about readability and testability, not a bug. Exact line count is 44 rather than 33 for the body.
- **Impact**: The `down` flag short-circuiting is subtle (set only on Unavailable, cleared never) and tied to the loop nesting; hard to test the todo-read policy without a Swarm.
- **Refactor direction**: Extract `async fn read_todos(s,&w.key,now,&mut todos,&mut down)` and `async fn read_prs(..) -> HashMap`, leaving run as: per workspace read prs, read todos, end_due_with, log.
- **Severity & priority**: Low · priority 20 · confidence 0.8
- **Status**: fixed

### `r4-complex-daemon-12` — Process runner: long fn with select! of five arms and conditional-guard polling

- **Category**: Appropriate complexity
- **Pattern**: Process runner: long fn with select! of five arms and conditional-guard polling
- **Location**: crates/overlord/src/processes/runner.rs: run_command (lines 290-371)
- **Evidence**: 82 lines; a `tokio::select!` loop with 5 branches, three using `if opts.x.is_some()` guards and re-checking `opts.x` inside the arm (`if opts.on_update.is_some()` guard then `if let Some(update)` inside; the same for `cancelled`, `abort`); a flag `aborted`; a drain phase with a two-level deadline/grace calculation that returns DEADLINE_CODE in 2 places.
- **Verification**: run_command at crates/overlord/src/processes/runner.rs:290-371 has a five-arm tokio::select! (wait, deadline, report, poll, abort). The report, poll and abort arms use is_some() guards and re-check the option inside the arm, and the aborted flag at line ~305 is required by the !aborted guard to avoid a spin. DEADLINE_CODE is returned at the deadline arm and in the drained-timeout branch, as claimed. Refactor only; splitting it needs care to keep the select semantics identical.
- **Impact**: The duplicate Option checks (guard + inner if-let) mean each arm's condition is expressed twice; a dropped `aborted` flag would spin the abort arm.
- **Refactor direction**: Split into `spawn_with_readers(params) -> Result<(Child, readers, out, err)>`, `wait_loop(child,pid,deadline,opts,out,err) -> Result<ExitStatus, ()>` and `drain(readers,deadline,pid)`; use `Option::map`-built futures (`pending()` fallback) instead of `if` guards plus rechecks.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: deferred: quality-r4-minor-bugs

### `r4-complex-node-5` — High parameter counts on internal async fns

- **Category**: Appropriate complexity
- **Pattern**: High parameter counts on internal async fns
- **Location**: crates/overlord/src/node/move.rs:960 back (8 params); node/uplink.rs:595 connection (7); upgrade/advise.rs:367 act (7)
- **Evidence**: back(deps, session, from, replica, file, e, taken) - replica/file/from/session travel together through the move rollback path; act takes db, env, auto, now, newer, installed, hand where newer/installed/auto/now are a fact bundle.
- **Verification**: back has 7 params, not 8 (crates/overlord/src/node/move.rs:960-968). connection has 7 with allow(clippy::too_many_arguments) (crates/overlord/src/node/uplink.rs:594-603). act has 7, including the adjacent newer and installed Option<&str> that a caller could transpose (crates/overlord/src/upgrade/advise.rs:367-375). This is real minor friction, and grouping the parameters is behaviour-preserving.
- **Impact**: Positional bool/f64/Option<&str> args are easy to transpose; call sites are opaque.
- **Refactor direction**: Group into a MoveStep {session, from, replica, file} and an AdviseFacts {auto, now, newer, installed}.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: partly fixed

### `r4-complex-orch-5` — High parameter count suppressed with allow(too_many_arguments)

- **Category**: Appropriate complexity
- **Pattern**: High parameter count suppressed with allow(too_many_arguments)
- **Location**: crates/overlord/src/store/task_links.rs:368 insert_pending; merge/train/lifecycle.rs:94 attach_in; merge/slots/transitions.rs:309 attach; merge/facts.rs:488 save_head_facts; merge/post_merge.rs:172 tell_red; merge/report_pins.rs:176 pin_reports and :201 pin_one
- **Evidence**: Seven fns with 8 parameters each, each carrying #[allow(clippy::too_many_arguments)] (facts.rs without even a reason). Same clump recurs: (db, key, repo, base/slot_no, pr, head/sha, now); call sites at merge/attach.rs:372 and :396 and slots transitions.rs:111 pass 8 positional args, several of the same type (&str,&str,&str,&str), easy to transpose.
- **Verification**: The 8-parameter fns exist: task_links.rs:368, train/lifecycle.rs:94, slots/transitions.rs:309, facts.rs:488 (whose allow at :487 has no reason), post_merge.rs:172 and report_pins.rs:176/:201. All except facts.rs carry an allow with a stated reason, so these are deliberate choices. The transposition risk is speculative: no wrong-argument call site was found (attach.rs:372, :396; transitions.rs:111 pass the right values). Downgraded to low. Param structs are feasible because no caller is off-limits.
- **Impact**: Transposed same-typed strings (repo/base/branch, repo/sha) compile and write wrong rows; adding a field changes every caller.
- **Refactor direction**: Introduce small value structs already half present (`task_links::Row`, `HeadOf`): e.g. `PendingLink{slug,repo,base,branch,slot_no}`, `AttachedPr{repo,base,pr,head}`, `HeadKey{repo,pr,sha}`; pass `(db, key, &struct, now)`; drop the allows.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: partly fixed: slots::attach takes HeadOf; facts allow given a reason

### `r4-complex-web-5` — Long function / many imperative effects in one component

- **Category**: Appropriate complexity
- **Pattern**: Long function / many imperative effects in one component
- **Location**: web/src/components/ui/animated-list.tsx AnimatedItem (lines 285-435)
- **Evidence**: About 150 lines and ~33 branch points: a focusin/focusout effect that tracks the last control, an enter-animation layout effect (box open, fade, tint, settle timer), and an exit effect with focus hand-off (neighbour/sameSlot/focusWith), fade, box-close, click guard and a promise join, before the tr/other render split.
- **Verification**: AnimatedItem (animated-list.tsx:285-435) holds three separate concerns in one body: a focusin effect at line 304, an enter useLayoutEffect at line 325 and an exit useEffect at line 355. Moving each into a hook in the same file is feasible if the effect declaration order is kept, so that React effect ordering is preserved.
- **Impact**: Three independent animation and focus concerns share one body and its refs, so changing the enter animation means reading the exit and focus logic too.
- **Refactor direction**: Split into `useLastFocused(node)`, `useEnterAnimation(node, {restored, flows, still, motion, itemKey})` and `useExitAnimation(node, {...})` hooks in the same file, and keep AnimatedItem as the composer of the three.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: fixed

### `r4-complex-web-6` — Long effect with many listeners

- **Category**: Appropriate complexity
- **Pattern**: Long effect with many listeners
- **Location**: web/src/features/chat/useStickToBottom.ts useStickToBottom layout effect (lines 79-185)
- **Evidence**: One useLayoutEffect of ~105 lines registers 10 listeners (scroll, wheel, touchstart, touchmove, keydown, focusin, pointerdown, pointermove, document pointerup/pointercancel) and a ResizeObserver. They share the closure `held` flag, and the effect removes all of them in a matching 11-line teardown.
- **Verification**: useStickToBottom.ts:80-185 is one layout effect that registers 10 listeners plus a ResizeObserver (lines 149-174) and mirrors them in an 11-line teardown (lines 172-182). The handlers share the `held` closure. Extracting the user-scroll listeners and registering them from one list keeps behaviour, provided the registration order is kept.
- **Impact**: Adding or removing an input source means editing the handler, the add list and the remove list in step, and the 'did the user scroll' detection cannot be tested apart from the following rule.
- **Refactor direction**: Extract `watchUserScroll(el): () => void`, which owns the wheel/touch/key/focus/pointer listeners and the `held` flag, and have byUser read it. Register listeners from one array so add and remove come from the same list.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: fixed

### `r4-design-orch-3` — Interface segregation gap: the session Backend trait still carries node-placement methods

- **Category**: Design principle adherence
- **Pattern**: Interface segregation gap: the session Backend trait still carries node-placement methods
- **Location**: crates/overlord/src/rpc/backend.rs trait Backend: node_of (L81), nodes (L87), links (L92), place (L97)
- **Evidence**: rpc/backend.rs declares 38 fns. node_of, nodes, links and place are default methods on the same trait as the session-host verbs. A host with no nodes answers them with None/empty or a no-op future instead of a separate capability the type system checks. This was reported as r3-design-orch-3 / design-orch-5 (deferred: sec-node-hardening), and rpc/backend.rs is no longer on the off-limits list.
- **Verification**: rpc/backend.rs:79-114 puts node_of, nodes, links, place and ask_approval on Backend, with defaults that return None, an empty list or a refusal. The design is deliberate: the doc comments say a backend that knows no node answers this way. Splitting the trait would touch every impl (supervisor/mod.rs:2031, rpc/remote.rs:176/554, on_runtime.rs:46, fake.rs:396) and their callers. This is a minor interface-segregation smell, not a medium.
- **Impact**: Every Backend implementation (the real one and rpc/fake.rs) carries node concerns. A caller cannot tell at compile time whether node placement is available.
- **Refactor direction**: Split the node methods into a NodePlacement trait (or an Option<&dyn NodePlacement> accessor on Backend), implemented only by hosts that have node links. Callers then ask for it explicitly.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: declined: deliberate design, cross-package churn

### `r4-design-web-3` — Duplicated logic (DRY): plugin settings get their own switch/choice/text controls next to settings/controls

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): plugin settings get their own switch/choice/text controls next to settings/controls
- **Location**: web/src/features/settings/PluginsPane.tsx (TextField l.379-429, SettingRow l.431-474) vs web/src/features/settings/controls/{TextControl,SwitchControl,ChoiceControl}.tsx; packages/core/src/plugins/settings.ts parseDraft vs packages/core/src/settings/textField.ts numberRefusal/useTextField
- **Evidence**: PluginsPane.TextField is a second draft/validate/Save form: typed-state draft, an aria-invalid Input, a Save button disabled unless the value changed and is valid, and an error line. TextControl already does this through useTextField. SettingRow inlines a Switch and a Select, though SwitchControl and ChoiceControl exist. Number validation exists twice: parseDraft checks min/max/step, numberRefusal checks whole number and min.
- **Verification**: PluginsPane.TextField (PluginsPane.tsx:379-429) runs its own draft, validate and Save cycle. SettingRow (431-474) inlines a Switch and a Select next to SwitchControl and ChoiceControl. Those controls take the SettingRow/ControlProps model with string writes (textField.ts:56-89; SwitchControl writes "on"/"off"), while plugin settings use SettingDecl with typed values. The divergences the finding names are real: no Revert, a typed draft not reset when the stored value changes, no On/Off word. However, the proposed refactor would change the plugin UI, so it does not preserve behaviour. A purely behaviour-preserving unification is not straightforward.
- **Impact**: The two settings surfaces drift. Plugin text fields have no Revert, keep a typed value that goes stale when the stored value changes, and show no On/Off label on switches. Changing the settings controls never reaches plugin settings.
- **Refactor direction**: Map a plugin SettingDecl to the settings row control model, with min/max/step and pattern added to the control's number/text variants, and render it with the existing controls. Keep parseDraft's rules as that control's validation. If the models must stay apart, at least share one validated text-field hook.
- **Severity & priority**: Low · priority 20 · confidence 0.65
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-react-core-3` — RC-04/RC-12: Effect prunes state that render could derive

- **Category**: react-core
- **Pattern**: RC-04/RC-12: Effect prunes state that render could derive
- **Location**: web/src/components/panel/PanelPage.tsx lines 67-85 (`replied` state and the [project, asks] effect)
- **Evidence**: `replied` is a list of ask ids. When `asks` changes, the effect calls `setReplied(was => was.filter(id => asks.some(a => a.id === id)))`, which is a synchronous setter computed purely from props. Render already filters `queue` by `replied` (l.71-74). Ids no longer in `asks` can never match a queue item, so pruning in an Effect only adds an extra render and commit on each snapshot. The effect's other job, dropSettledDrafts, is a real external sync and should stay.
- **Verification**: PanelPage.tsx:76-85 prunes replied inside the [project, asks] effect. The setter returns `was` unchanged when nothing is pruned (l.80-81), so the extra render happens only when a replied ask actually leaves the snapshot, not on every refresh as claimed. Stale ids cannot match queue items in the render filter (l.71-74), so dropping the prune, or deriving the live set at render, preserves output. Minor.
- **Impact**: On every snapshot refresh where a replied ask dropped out, the panel and its context subtree get a second render and commit. The state also has two sources of truth for which ask was settled.
- **Refactor direction**: Keep the dropSettledDrafts effect. Remove the setReplied call and let stale ids stay harmless, since the render filter ignores them. Or compute the live set at render, `const live = replied.filter(id => asks?.some(a => a.id === id))`, and use it in the filter.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: fixed

### `r4-react-tooling-1` — Rule 4/5: cross-frame data cast to a type without the runtime check its sibling handlers do

- **Category**: react-tooling
- **Pattern**: Rule 4/5: cross-frame data cast to a type without the runtime check its sibling handlers do
- **Location**: web/src/features/plugins/kit/bridgeCore.ts: session-event handler in the onFrame map (lines 229-240)
- **Evidence**: The `changed` handler at 209-218 checks its payload with `isTopics(topics)` before calling listeners, and `result` checks `typeof id === "number"`. `session-event` only checks `typeof event === "object" && event !== null`, then calls `listener(session, event as PluginSessionEvent)`. The comment explains the cast with 'relayed as the host read them', so no parser runs on the plugin side. Any object that arrives from the parent becomes a typed PluginSessionEvent.
- **Verification**: web/src/features/plugins/kit/bridgeCore.ts:233-237 checks only typeof session === "string" and that event is a non-null object, then calls listener(session, event as PluginSessionEvent) with no field-level guard. The sibling handlers check their payloads first: `changed` uses isTopics (line 213) and `theme` uses isTheme (line 198). The payload originates from the host relay (packages/core/src/plugins/sessionRelay.ts, typed PluginSessionEvent), so a shape drift is a plugin-side type lie rather than an observed runtime failure. Not a BUG; a missing guard that matches the file's own convention. Adding an isPluginSessionEvent guard keeps well-formed behaviour identical; the test at bridgeCore.test.ts:306-307 already exercises rejection of null events and non-string sessions.
- **Impact**: A plugin listener that switches on the event's kind or reads its fields gets typed access to fields nobody checked. A host-side change in the relayed shape compiles on both sides and fails only at runtime inside plugin code. This is also the only frame kind in this map that trusts its payload's shape.
- **Refactor direction**: Add an `isPluginSessionEvent` guard (or a zod schema shared from @overlord/core next to the PluginSessionEvent type) and call listeners only when it passes, the same way `changed` uses `isTopics`. Behaviour for well-formed events stays the same.
- **Severity & priority**: Low · priority 20 · confidence 0.9
- **Status**: fixed

### `r4-react-tooling-2` — Rule 7: dependent and mutually exclusive props modelled as independent optional booleans

- **Category**: react-tooling
- **Pattern**: Rule 7: dependent and mutually exclusive props modelled as independent optional booleans
- **Location**: web/src/features/chat/EventLine.tsx: Props (lines 10-44) and EventLine (lines 51-72)
- **Evidence**: The docs say `wraps` means 'the detail is all there is to open … with no body', so it excludes `body`. `detailInBody` ('the body holds the detail in full') and `findable` ('keep a closed body in the page') only mean something when there is a `body`. All four are independent optionals (`body?: ReactNode`, `wraps?: boolean`, `detailInBody?: boolean`, `findable?: boolean`). The body derives `opens = body !== undefined || wraps` and `drawn = body !== undefined && (open || findable)`, so `<EventLine wraps body={…}>` and `<EventLine findable>` with no body type-check and quietly do something unspecified. Callers: IrcLine.tsx:51-52 and Thinking.tsx:17 (detailInBody/findable with a body), Message.tsx:184 (wraps).
- **Verification**: web/src/features/chat/EventLine.tsx:10-44 declares body, wraps, detailInBody and findable as independent optionals. Lines 71-72 derive opens = body !== undefined || wraps and drawn = body !== undefined && (open || findable), so `wraps` with `body`, or `findable`/`detailInBody` without `body`, type-check and are silently ignored or combined without a spec. Current callers are consistent with the docs: Message.tsx:184 passes wraps with no body, IrcLine.tsx:51-52 and Thinking.tsx:17 pass detailInBody/findable with a body, and tests/stories use the same valid combinations. The issue is a type-level modelling gap, not a runtime defect, so no BUG label. A discriminated-union Props refactor is behaviour-preserving.
- **Impact**: The type lets through 2^3 combinations that the docs rule out. The reader has to rebuild the valid ones from comments and the derived flags, and a wrong combination fails silently instead of at compile time.
- **Refactor direction**: Replace the four props with a discriminated `opens` prop: `{ kind: 'line' } | { kind: 'wraps' } | { kind: 'body'; body: ReactNode; detailInBody?: boolean; findable?: boolean }`, or two exclusive branches `{ body: ReactNode; detailInBody?; findable?; wraps?: never } | { wraps: true; body?: never; … }`. The rendering logic stays the same.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: declined: a discriminated-union Props (body xor wraps) breaks EventLine.stories.tsx `satisfies Meta` typing (Partial of a union) and needs story rewrites; grouping would churn five callers.

### `r4-state-daemon-8` — Duplicated shared-state type aliases

- **Category**: State management
- **Pattern**: Duplicated shared-state type aliases
- **Location**: crates/overlord/src/mesh.rs: type Pending (l.83) and crates/overlord/src/mesh_bridge.rs: type Pending (l.143); crates/overlord/src/processes/runner.rs: type Tail (l.243) and crates/overlord/src/lavish/runtime.rs: pub type Tail (l.93)
- **Evidence**: `Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>` is aliased `Pending` in both mesh.rs and mesh_bridge.rs; `Arc<Mutex<VecDeque<String>>>` is aliased `Tail` in both runner.rs and lavish/runtime.rs, each with its own trimming logic.
- **Verification**: Identical aliases exist: Pending at mesh.rs:83 and mesh_bridge.rs:143, and Tail at processes/runner.rs:243 and lavish/runtime.rs:93 (lavish/runtime.rs is not off-limits). The tail trims differ: runner.rs:259-260 pops after the push when the length exceeds TAIL_LINES=200, while runtime.rs:179-180 pops before the push when the length equals TAIL_LINES=20. A shared bounded-tail type therefore needs the cap as a parameter to stay behaviour-preserving. Duplication of a type alias is minor friction, not a bug.
- **Impact**: Same shared-state shape defined twice under the same name; changes to receipt or tail handling must be mirrored.
- **Refactor direction**: Keep one `Pending` (mesh.rs, re-used by mesh_bridge) and one bounded `Tail` type with its push/trim method shared by processes and lavish.
- **Severity & priority**: Low · priority 20 · confidence 0.9
- **Status**: partly fixed: the `Tail` half is deferred: quality-r4-minor-bugs (processes/runner.rs is held by that ticket)

### `r4-state-rustlib-2` — Hidden side effect / thread-local ambient routing

- **Category**: State management
- **Pattern**: Hidden side effect / thread-local ambient routing
- **Location**: crates/overlord-core/src/state.rs LOG_SINK, set_log_sink, log_sink (l.253-269)
- **Evidence**: A `thread_local! RefCell<Option<LogSink>>` decides where log lines go. The caller (crates/overlord/src/cli/mod.rs run_leaf l.672-681) has to set it on the current thread, copy it into every runtime worker via `on_thread_start`, and clear it with an `Unsink` Drop guard because overlordd's blocking threads are reused. The readers (telemetry/subscriber.rs:109,141, telemetry/otel.rs:396) consult it with no parameter.
- **Verification**: LOG_SINK is a thread-local (crates/overlord-core/src/state.rs:257-269). Three sites keep it right together: run_leaf sets it, on_thread_start copies it, and the Unsink Drop guard clears it (crates/overlord/src/cli/mod.rs:643-688). The Drop guard covers the 'missed clear' risk, so that risk is not real. A thread spawned outside the runtime would still log to stderr, but no failing path is shown, so Medium is overstated. Scoping a tracing Dispatch per task could change where logs from blocking or spawned work land, so the fix is not clearly behaviour-preserving.
- **Impact**: Where a log line ends up depends on which OS thread emits it, not on the call. Any thread a verb starts outside the instrumented runtime (std::thread::spawn, for example guard/shell.rs's guard-parse thread) silently writes to the daemon's stderr instead of the client's. A missed clear would send one client's logs to the next verb that runs on that pooled thread. Correctness depends on three cooperating sites in two crates.
- **Refactor direction**: Carry the sink in the tracing span/context of the verb (a span field or `tracing::Dispatch` scoped with `with_default` around the verb's future) so it follows the task rather than the thread, and remove the thread-local and its set/clear protocol.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-state-web-3` — Mutable ref bag written across parent/child components

- **Category**: State management
- **Pattern**: Mutable ref bag written across parent/child components
- **Location**: web/src/features/asks/AskDialog.tsx type Frame (lines 351-356), AskDialog frame/leaving (lines 444-466), AskForm layout effects (lines 538-551)
- **Evidence**: AskDialog creates `frame` once ({form, dismiss, height, leave}) and passes it to AskForm. AskForm writes the parent's state through it on every render (`frame.dismiss.current = close` in an effect without deps) and on unmount (`frame.leave(node)`, which writes AskDialog's `leaving` ref with eight measured fields); AskDialog's layout effect then reads and clears `leaving` and drives `step(...)` with `frame.height`. Data flows child→parent only through these mutations; none of it is visible in AskForm's props beyond the opaque `frame`.
- **Verification**: Confirmed: Frame (AskDialog.tsx:351-356) is created once in AskDialog (444-465); AskForm writes frame.dismiss.current in a layout effect without deps (538-540) and calls frame.leave(node) in its unmount cleanup (542-549); AskDialog's layout effect (467-483) then reads and clears `leaving` and drives step(). This is deliberate and commented ('React runs this before it takes the node out'), and React does guarantee the old child's cleanup runs before the parent's layout effect, so it works today; the cost is comprehension, hence low. A refactor is feasible but must keep that commit order and the StrictMode guard on shown.current, so the risk is moderate.
- **Impact**: The hand-off between one ask's form and the next depends on effect ordering across two components (child cleanup before parent layout effect); a reader must trace four mutable cells to see who writes what, and reordering or memoising either component can break the transition silently.
- **Refactor direction**: Move the transition into one hook owned by AskDialog (e.g. useAskStep(box, formRef)) that measures the outgoing form in its own layout-effect cleanup keyed on ask.id, and pass AskForm explicit `formRef` and `onDismissChange`/`dismiss` props instead of the Frame bag.
- **Severity & priority**: Low · priority 20 · confidence 0.8
- **Status**: declined: the child-unmount-before-parent-layout-effect commit order and the StrictMode guard are the mechanism; reworking it needs browser verification of the transition and the verifier rated the risk moderate for a low comprehension gain.

### `r4-complex-daemon-6` — Seven-parameter write path repeated over a (db, env, key, id) data clump

- **Category**: Appropriate complexity
- **Pattern**: Seven-parameter write path repeated over a (db, env, key, id) data clump
- **Location**: crates/overlord/src/config/settings.rs: finish, set_setting, plan_set (lines 593-690), plus plan_unset/unset_setting/static_write
- **Evidence**: finish, set_setting and plan_set each take 7 params (db, env, key, id, value|planned, now|reset, opts); unset_setting/plan_unset 6; static_write 7 (line 516). `(db, env, key, id)` is threaded identically through ~10 functions, and `plan_set` has 3 sequential branches ending in 4 distinct return shapes (dynamic slot, static write, own verb, reread). It has two `mut` flags/Options (`dynamic`, `handled` in plan_unset) used only to carry a result out of a `for ... break` loop.
- **Verification**: finish/set_setting/plan_set (crates/overlord/src/config/settings.rs:593-690) each take 7 params threading (db, env, key, id); key and id are both &str. plan_set's `dynamic` loop-break (630-636) can become find_map(..transpose()).transpose()? with identical semantics. A Target struct is a feasible behaviour-preserving refactor; no bug found.
- **Impact**: Every new setting verb must repeat the clump; mistakes like swapping `key` and `id` (both &str) are invisible to the type checker.
- **Refactor direction**: Introduce `struct Target<'a> { db: &'a Db, env: &'a Env, key: &'a str, id: &'a str }` for those functions and replace the `dynamic`/`handled` loops with `slots().into_iter().find_map(..)` / `.any(..)`.
- **Severity & priority**: Low · priority 18 · confidence 0.7
- **Status**: partly fixed: the loop-carried flags are gone; the (db, env, key, id) Target struct is not introduced

### `r4-arch-api-6` — Inverted layering: the API bootstrap calls a CLI verb module

- **Category**: Architecture coherence
- **Pattern**: Inverted layering: the API bootstrap calls a CLI verb module
- **Location**: crates/overlord/src/api/mod.rs:370 (crate::cli::enroll::enroll_host); crates/overlord/src/cli/enroll.rs enroll_host l.58
- **Evidence**: The HTTP layer's startup calls `crate::cli::enroll::enroll_host` (the only non-test caller outside cli/enroll.rs), a function living in the `overlord client enroll` verb module, which itself depends on crate::client and store::tokens.
- **Verification**: api/mod.rs:370 calls crate::cli::enroll::enroll_host (cli/enroll.rs:58), so daemon startup depends on a CLI verb module. The call site api/mod.rs is off-limits, and the finding is already marked deferred #175. The fix cannot be made now without touching that file.
- **Impact**: Daemon startup depends on a CLI verb file; moving or changing the enroll verb silently affects overlordd boot.
- **Refactor direction**: Move enroll_host into crate::client (beside client_file/Endpoint) or store::tokens and call it from both cli/enroll.rs and api/mod.rs.
- **Severity & priority**: Low · priority 15 · confidence 0.85
- **Status**: deferred: held by #175

### `r4-arch-orch-6` — Leaky ownership: merge_slot columns written outside merge/slots (remaining parts of r3-arch-orch-5; ci.rs now free)

- **Category**: Architecture coherence
- **Pattern**: Leaky ownership: merge_slot columns written outside merge/slots (remaining parts of r3-arch-orch-5; ci.rs now free)
- **Location**: crates/overlord/src/merge/ci.rs record_override:172-180 (UPDATE merge_slot SET ci_override_head...), slot_ci:116-124 (reads those columns); merge/repo_moves.rs move_carried_slots_in:~78 (UPDATE OR IGNORE merge_slot SET repo), move_slot:138-142 (UPDATE merge_slot SET repo)
- **Evidence**: merge/slots/{rows,transitions,settle}.rs own the merge_slot row; ci.rs writes ci_override_head/ci_override_checks directly and land.rs adopt_update:511 rewrites ci_override_head in its own UPDATE, so the override column is maintained from two files outside slots; repo_moves.rs rewrites merge_slot.repo with raw SQL twice.
- **Verification**: merge/ci.rs record_override:172-180 writes ci_override_head/ci_override_checks directly (and land.rs:511 rewrites ci_override_head), without bumping updated_ts. The repo_moves.rs:78/141 part is weaker: that module's purpose is moving the repo column across every table (merge_train, merge_reviews, ...), so its merge_slot write is cohesive there. Adding a slots::set_ci_override helper with identical SQL keeps behaviour.
- **Impact**: A change to the slot row (column rename, updated_ts rule — record_override and move_slot do not bump updated_ts while slots' writers do) must be found by grep across merge/ instead of in slots/rows.rs.
- **Refactor direction**: Add slots::set_ci_override and slots::set_repo (same SQL) in merge/slots/rows.rs and call them from ci.rs, repo_moves.rs and the land head-adoption helper.
- **Severity & priority**: Low · priority 15 · confidence 0.55
- **Status**: partly fixed: repo_moves left

### `r4-clarity-orch-1` — Cryptic names: one-letter parameter for the central context type

- **Category**: Code clarity
- **Pattern**: Cryptic names: one-letter parameter for the central context type
- **Location**: crates/overlord/src/swarm, merge, rpc, store (157 `s: &Swarm` parameters, e.g. swarm/reconcile.rs tell_failed/show_main_failed, swarm/pr_facts.rs ReadKeys::of, merge/pass.rs tell/read_facts)
- **Evidence**: `rg 's: &(Swarm|Arc<Swarm>)'` gives 157 hits in the slice against 5 for `swarm: &Swarm`. The same files also use `v: &Vocabulary` (6), `p: &Part` (14), `d: &Due` (3), `f: &FailedSession`, `r: &Refusal`, `k: Result<ReadKey,..>` (pr_facts.rs:434). In merge/pass.rs `s` is the Swarm while `t`/`a` are other things.
- **Verification**: `s: &Swarm` is used everywhere, e.g. merge/pass.rs:63,112 and merge/land.rs:1066. It is a consistent repo-wide convention rather than ambiguity, though single letters like `t: &Slot` (merge/pass.rs:63) do slow reading. A rename is mechanical and preserves behaviour, but it touches many files, and some sites (merge/ci_red.rs:168, merge/link_notice.rs:214) are off-limits.
- **Impact**: Readers cannot tell what `s`, `p`, `d` or `v` is without jumping to the signature; `s` also collides with session/slot/state locals in the same functions.
- **Refactor direction**: Rename mechanically (lsp rename) to `swarm`, `vocabulary`, `part`, `due`, `failed`, `refusal`; keep one name per type.
- **Severity & priority**: Low · priority 15 · confidence 0.8
- **Status**: declined: renaming `s: &Swarm` across ~157 signatures in swarm/merge/rpc/store (several in files other PRs hold) is churn without a defect; the convention is consistent

### `r4-clarity-orch-2` — Inconsistent terminology / cryptic name: bare `key` for the workspace key, colliding with other keys

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology / cryptic name: bare `key` for the workspace key, colliding with other keys
- **Location**: crates/overlord/src/swarm, merge, store, rpc: 637 `key: &str` parameters (e.g. store/tickets.rs, swarm/part_edit.rs:62, swarm/pr_facts.rs:423 `workspace: &str`, swarm/reconcile.rs:824 `main_failed_key(workspace)`)
- **Evidence**: `key: &str` appears 637 times and always means the workspace key, while `workspace: &str` is used for the same value in pr_facts.rs:423, reconcile.rs:824, restore.rs:253 and the structs Due/Slot use `workspace`. In swarm/pr_facts.rs the same function family has a `ReadKey`, `read_key(...)`, `ReadKeys` and a workspace `workspace`; swarm/alerts.rs:329 `host_alert_id(key, episode)` and part_edit use `key` beside `id`/`rule.id`.
- **Verification**: Most signatures name the workspace key `key: &str`, and a few outliers name it `workspace`, e.g. swarm/pr_facts.rs:423 `of(&mut self, s, workspace, repo)` beside the ReadKey family. The dominant `key` usage is a consistent convention, so this is naming friction, not measurable duplication; downgraded to low. Renaming the few outliers preserves behaviour.
- **Impact**: The same concept has two names; `key` is ambiguous beside rule keys, read keys and map keys, and every signature `(db, key, slug)` hides that it is (workspace, ticket).
- **Refactor direction**: Pick one name (`workspace`) for the workspace key in signatures; at minimum rename the 3 `workspace: &str` outliers or the `ReadKey` family so only one concept is called key per module.
- **Severity & priority**: Low · priority 15 · confidence 0.65
- **Status**: declined: `key: &str` for the workspace key is the dominant, consistent convention; renaming the few outliers does not pay for the churn

### `r4-clarity-rustlib-3` — Inconsistent naming of unit-suffixed constants

- **Category**: Code clarity
- **Pattern**: Inconsistent naming of unit-suffixed constants
- **Location**: overlord-node-proto/src/vault.rs:17-29 (GRANT_MIN_S, GRANT_DEFAULT_S, GRANT_MAX_S, APPROVAL_WITHIN_S), overlord-node-proto/src/lib.rs:617-619 (EXEC_TIMEOUT_*_S), overlord-core/src/clock.rs:80 (DAY_SECONDS), overlord-core/src/exec.rs:26,428,433 (RUN_TIMEOUT, KILL_GRACE as Duration)
- **Evidence**: Seconds are named `_S` in node-proto, `_SECONDS` in clock.rs, and carried as typed `Duration` with no suffix in exec.rs, all as bare `u32` or `f64` constants within one workspace.
- **Verification**: vault.rs:17-29 (GRANT_*_S, APPROVAL_WITHIN_S) and lib.rs:617-619 (EXEC_TIMEOUT_*_S) use `_S`, clock.rs:80 uses `_SECONDS`, exec.rs:26,428 carry Duration without suffix. The inconsistency is real but minor; Duration constants need no suffix. Renaming the pub consts across the workspace is mechanical.
- **Impact**: The unit is encoded by three different conventions. `_S` is easy to misread as a size or a status, and u32 seconds beside Duration values invites unit errors at call sites.
- **Refactor direction**: Pick one suffix (`_SECS`) for scalar second constants, and expose a Duration form where callers convert (const fn).
- **Severity & priority**: Low · priority 15 · confidence 0.7
- **Status**: declined: the `_S` suffix mirrors the wire fields it bounds (`timeout_s`, `duration_s`), the constant name is embedded in the committed contract schemas (contract/node/v1/*.schema.json descriptions cite `APPROVAL_WITHIN_S`), and renaming touches ~8 files of other packages; Duration constants need no suffix.

### `r4-clarity-web-8` — Unexplained numeric column widths in column definitions

- **Category**: Code clarity
- **Pattern**: Unexplained numeric column widths in column definitions
- **Location**: web/src/features/sessions/columns.tsx:419-533; web/src/features/inbox/columns.tsx:244-304; web/src/features/processes/columns.tsx:194,226,285; web/src/features/roles/columns.tsx:221; web/src/features/schedules/columns.tsx:18,53
- **Evidence**: About 25 bare `size`/`minSize`/`maxSize` pixel literals (104, 128, 136, 144, 160, 168, 176, 224, 240, 288, 320) with no named scale; near-duplicates (160/168/176, 224/240) differ with no stated reason.
- **Verification**: Bare pixel widths exist as cited, e.g. web/src/features/sessions/columns.tsx:421-422,475-476,532-533, inbox/columns.tsx:244-246,290, processes/columns.tsx:194,226,285, roles/columns.tsx:221-222, schedules/columns.tsx:18-19,53. Near-duplicate values (160/168/176, 224/240) have no stated rationale. Per-column literals are idiomatic TanStack, so impact is minor comprehension friction; replacing with named constants of identical values preserves behaviour.
- **Impact**: Widths can't be compared or tuned consistently across tables; the reason for each value is invisible.
- **Refactor direction**: Define a small named width scale (e.g. COL_NARROW/COL_TIME/COL_NAME) in features/table and use it in the column files.
- **Severity & priority**: Low · priority 15 · confidence 0.8
- **Status**: partly fixed: roles/schedules columns left

### `r4-complex-web-2` — High parameter count / data clump

- **Category**: Appropriate complexity
- **Pattern**: High parameter count / data clump
- **Location**: web/src/features/chat/Composer.tsx Props (lines 54-84)
- **Evidence**: 17 props. Five of them are session command callbacks that always travel together (prompt, abort, deliver, compact, startNew, plus onRewound), and `cited`/`setCited` form a state pair. The useSend call then takes 16 named fields.
- **Verification**: Props has 17 fields (Composer.tsx:56-84), and prompt/abort/deliver/compact/startNew travel together. The grouping would change the props contract, which forces an edit of the caller at SessionChat.tsx:245, and SessionChat.tsx is off-limits. The stories and tests also pass props by spread.
- **Impact**: Every caller (SessionChat, stories, tests) has to thread 17 values, and adding a session command changes Props, the destructure and the call sites.
- **Refactor direction**: Group the session commands into one `commands: { prompt, abort, deliver, compact, startNew }` object and the citation pair into `citations: { cited, setCited }`, then pass them through to useSend/useComposerRoute/useBuiltins unchanged.
- **Severity & priority**: Low · priority 15 · confidence 0.75
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-complex-web-9` — High parameter count

- **Category**: Appropriate complexity
- **Pattern**: High parameter count
- **Location**: web/src/components/SandboxFrame.tsx SandboxFrame; web/src/features/chat/ApprovalShell.tsx ApprovalShell; web/src/features/settings/SettingsPage.tsx Panes
- **Evidence**: Destructured prop counts: SandboxFrame 17, ApprovalShell 16, Panes 14, all above the >6 Medium threshold for parameter count. Toolbar, Navigator and ModelPicker take 12 each (ModelPicker: composer, disabled, live, onClose, onOpen, open, project, query, served, session, setQuery, thinking, where open/onOpen/onClose and query/setQuery are state pairs).
- **Verification**: The counts hold: SandboxFrame takes 17 destructured props (web/src/components/SandboxFrame.tsx:40-57), ApprovalShell 16 (web/src/features/chat/ApprovalShell.tsx:22-39), Panes 14 (web/src/features/settings/SettingsPage.tsx:281-295) and ModelPicker 12, with the open/onOpen/onClose and query/setQuery pairs (web/src/features/chat/ModelPicker.tsx:185-198); Toolbar and Navigator were not counted. Every prop is documented and typed, so this is comprehension friction rather than a defect, and Low is the right rating. Grouping is safe for ApprovalShell, Panes and ModelPicker. SandboxFrame's part must wait, because its caller web/src/features/plugins/PluginFrame.tsx:344 is off-limits.
- **Impact**: Wide prop lists couple each caller to every option and hide the data clumps that travel together.
- **Refactor direction**: Group the controlled-state pairs into objects (e.g. ModelPicker `popover: {open, onOpen, onClose}` and `search: {query, setQuery}`) and the target identity into `{project, session}`. Keep the components' behaviour unchanged.
- **Severity & priority**: Low · priority 15 · confidence 0.8
- **Status**: partly fixed: ApprovalShell takes `command {label, text}` and `answer {open, deciding, approveLabel, deniable, onApprove, onDeny}` (both callers updated). ModelPicker (callers Composer + features/setup/ModelPart), Panes (features/settings, not my files) and SandboxFrame (caller PluginFrame.tsx, held #175) are left.

### `r4-design-web-4` — Duplicated logic (DRY): two hand-rolled ARIA window-splitter resize handles

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): two hand-rolled ARIA window-splitter resize handles
- **Location**: web/src/features/dock/Dock.tsx (ResizeHandle l.48-~110) vs web/src/features/table/ResizeHandle.tsx (ResizeHandle l.68-145)
- **Evidence**: Both are a focusable `div` with a biome-ignore for useSemanticElements and role separator, aria-orientation=vertical, aria-valuemin/max/now, pointer capture on drag, and an onKeyDown map from Arrow/Home/End keys to a clamped width. The dock version reports percentages and has no Shift step or double-click reset; the table version reports pixels, steps 4x with Shift, and resets on double-click.
- **Verification**: Both handles are focusable role=separator divs with a biome-ignore, pointer capture and a key-to-width map (Dock.tsx:48-107, table/ResizeHandle.tsx:68-145). The semantics differ substantially. The dock widens on ArrowLeft, tracks the absolute pointer against the frame edge, and commits on lost capture. The table measures the drag from its start point, has Shift steps and a double-click reset, and ignores non-primary buttons. A shared hook would need to be parameterised on most of these points, so the duplication is shallow. It is a minor inconsistency, low severity. A behaviour-preserving extraction is possible but of limited value.
- **Impact**: Keyboard and a11y behaviour of resizable splits differs between the dock and table columns, and a fix to one (for example coarse-pointer hit area or Shift stepping) does not reach the other.
- **Refactor direction**: Extract a shared splitter hook (pointer drag with capture, key-to-width map, clamping, aria values) used by both handles. Each handle keeps its own styling and its own unit for aria-valuenow.
- **Severity & priority**: Low · priority 15 · confidence 0.6
- **Status**: declined: shallow duplication

### `r4-react-tooling-3` — Rule 9: legacy cloneElement used to add children to an element built two lines earlier

- **Category**: react-tooling
- **Pattern**: Rule 9: legacy cloneElement used to add children to an element built two lines earlier
- **Location**: web/src/features/chat/navigator/Contents.tsx: line rows render (lines 276-309)
- **Evidence**: `const button = (<button … />)` is built without children. The non-compact branch then calls `cloneElement(button, undefined, node, <span className="truncate">{title}</span>)` to add them, and the compact branch passes `button` to `TooltipTrigger render={button}` with `{node}` as children. `cloneElement` is listed under React's Legacy APIs, and its result is typed loosely, so the children passed this way are not checked against the button's props.
- **Verification**: web/src/features/chat/navigator/Contents.tsx:276-309: `button` is built without children (lines 276-286), the non-compact branch calls cloneElement(button, undefined, node, <span className="truncate">{title}</span>) at line 303, and the compact branch passes the same element as TooltipTrigger render={button} with {node} as children. The children of one button are therefore supplied two different ways, and cloneElement is a legacy API. Not a BUG. Replacing it with a small lineButton(children) function keeps DOM output identical; the file is not off-limits.
- **Impact**: The children of the same visual button are written in two different ways. A reader has to know cloneElement's (element, props, ...children) signature to see that the expanded row draws the icon plus the title. Any props change to `button` has to be checked against both paths.
- **Refactor direction**: Make the button a small function `const lineButton = (children?: ReactNode) => <button …>{children}</button>`. Use `render={lineButton()}` in the tooltip branch and `lineButton(<>{node}<span className="truncate">{title}</span></>)` in the other, and drop the `cloneElement` import. The DOM output stays the same.
- **Severity & priority**: Low · priority 15 · confidence 0.9
- **Status**: fixed

### `r4-state-daemon-5` — Health state held in a module-level global instead of the daemon's composition

- **Category**: State management
- **Pattern**: Health state held in a module-level global instead of the daemon's composition
- **Location**: crates/overlord/src/omp.rs: static READY (l.222-223), ready() (l.226), refresh_readiness (l.232-242); consumers api/mod.rs:379, daemon/mod.rs:604-610
- **Evidence**: `static READY: LazyLock<Mutex<Result<(), String>>>` is written by `refresh_readiness` (a `()`-returning async fn that mutates the global) from the daemon loop and read by the zero-argument `ready()` that `/healthz` installs as `HealthCheck(Arc::new(crate::omp::ready))`. The API already has a seam (`deps.seams.health`), but production binds it to the global.
- **Verification**: omp.rs:222-242 holds readiness in a static READY that refresh_readiness mutates (called from daemon/mod.rs:604,610) and that ready() reads. Production binds the health seam to it at api/mod.rs:379, and api/mod.rs is off-limits, so the suggested fix (passing a readiness value into the API) needs an off-limits file. The impact is limited to test-process sharing.
- **Impact**: Readiness is per-process, not per-daemon: two daemons or API fixtures in one test process share one answer, and `refresh_readiness`'s side effect is invisible in its signature.
- **Refactor direction**: Make readiness a value (e.g. `OmpReadiness(Arc<Mutex<Result<(), String>>>)`) created in daemon::main, refreshed by the loop and passed into the API's health seam; delete the static.
- **Severity & priority**: Low · priority 15 · confidence 0.75
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r4-state-orch-4` — Daemon-lifetime episode map never pruned for sessions that no longer exist

- **Category**: State management
- **Pattern**: Daemon-lifetime episode map never pruned for sessions that no longer exist
- **Location**: crates/overlord/src/swarm/hung.rs hung_idle (lines 433-498) and hung_all (lines 503-532)
- **Evidence**: Episodes are removed only on Step::Recover (line 466); a watched session without pane, or not agent-owned, hits `continue` before decide(), and a session closed/deleted is not in `watched` at all. hung_all then iterates every told episode with the workspace prefix and calls take_back_from on every pass (lines 518-529), so a told episode of a vanished session is retried and logged each tick for the daemon's life.
- **Verification**: swarm/hung.rs:466 is the only removal from the episode map, so the episode of a session that disappears stays in the map. The claimed repeated DB write and log per tick is overstated: take_back_from (reviewer/requests.rs:1037-1051) iterates held_requests, so it writes and logs nothing once the reviewer holds nothing. A prune must keep a told episode whose reviewer still holds requests (hung.rs:518-529 relies on that retry). It is therefore safe only when the episode is pruned after its held requests are empty.
- **Impact**: Stale in-memory state grows with every hung-then-gone session and drives a repeated DB write/log every pass.
- **Refactor direction**: After building `watched` in hung_idle, `episodes.retain` entries whose `<key>:` prefix matches but whose name is not in the watched set.
- **Severity & priority**: Low · priority 15 · confidence 0.6
- **Status**: fixed

### `r4-clarity-orch-3` — Inconsistent terminology: ticket / subject / task for the same entity

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: ticket / subject / task for the same entity
- **Location**: crates/overlord/src/store/task_links.rs (module doc lines 1-9), store/tickets.rs:2, merge/pass.rs:100 (`read task`), swarm/waiting_on.rs (`no task ahead of it`), store/notes.rs
- **Evidence**: rg counts in swarm/merge/rpc/store: ticket 934, subject 304, task 369. store/task_links.rs line 1-9 says `task` six times and `ticket` in the same paragraph, `How` enum docs say `ticket`, table `task_links` has column `slug`; the table of tickets is `subjects`; tickets.rs:2 documents the alias `ticket (TS "subject")`; merge/pass.rs logs `read task` for a Slot read.
- **Verification**: store/task_links.rs:1-9 says 'task' for what store/tickets.rs:1-2 calls a ticket, so the terminology is mixed. One cited piece of evidence is wrong: merge/pass.rs:100 'read task' refers to the tokio spawn_blocking task, not a ticket. 'no task ahead of it' at swarm/waiting_on.rs:366 is user-visible text, so changing it would change output. Only doc comments can be renamed safely.
- **Impact**: A new reader cannot tell whether task, ticket and subject are three things; log and doc text for one entity uses three words, and `task` also means a merge slot's task.
- **Refactor direction**: Write the glossary once (ticket = Rust name, subject = wire/table name only) and rename doc comments, log lines and `task_links` prose to `ticket`.
- **Severity & priority**: Low · priority 12 · confidence 0.6
- **Status**: partly fixed: doc comments only

### `r4-complex-web-7` — Long function

- **Category**: Appropriate complexity
- **Pattern**: Long function
- **Location**: web/src/components/ImageViewer.tsx Viewer (lines 170-396)
- **Evidence**: 227 lines, ~33 branch points. Fit-ratio sizing, a fullscreen sync effect, double-click zoom (`doubled`, 4 early returns), touch swipe/double-tap detection (onPointerDown/onPointerUp), the F hotkey and a ~110-line toolbar+stage JSX are all in one component.
- **Verification**: Viewer (ImageViewer.tsx:170-396) is ~227 lines and mixes sizing, a fullscreen effect, the doubled, onPointerDown and onPointerUp handlers (lines 226-276), the F hotkey and the toolbar JSX. The impact is overstated: the gesture maths (isSwipeDown, isDoubleTap, zoomAbout, zoomTarget) is already in @overlord/core/imageViewer/gestures (lines 14-20) and can be tested without rendering, so only thin wiring remains. A hook or toolbar extraction is behaviour-preserving.
- **Impact**: The gesture logic (swipe-down to leave, double tap, zoom toggle) can only be exercised by rendering the full dialog.
- **Refactor direction**: Extract `useViewerGestures({expanded, setExpanded, zoom, stage, ratio, onZoom})` returning {onPointerDown, onPointerUp, doubled} and `useFullscreenSync(popup, expanded, setExpanded)`. Move the toolbar buttons into a ViewerBar component.
- **Severity & priority**: Low · priority 12 · confidence 0.6
- **Status**: partly fixed: `useFullscreenSync` extracted; gesture hook and ViewerBar left (they share six refs and state with the stage). ImageViewer.test.tsx passes.

### `r4-state-orch-5` — Process-global mutable singleton outside the Swarm composition root

- **Category**: State management
- **Pattern**: Process-global mutable singleton outside the Swarm composition root
- **Location**: crates/overlord/src/swarm/worktree.rs REPO_LOCKS / repo_lock (lines 31-41)
- **Evidence**: static REPO_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> grows one entry per repository path and is never pruned; every other shared handle in swarm is a Swarm field injected at construction (swarm/mod.rs:74-97).
- **Verification**: swarm/worktree.rs:35-41 declares a process-global REPO_LOCKS LazyLock map that is never pruned, unlike the handles swarm injects through its fields. The growth is one entry per physical repository path, which is negligible. The real cost is hidden global state shared across Swarm instances and tests. Pruning entries whose Arc::strong_count is 1 after use, or moving the map into Swarm, preserves behaviour.
- **Impact**: Hidden global state shared across tests and Swarm instances; the map leaks entries for removed repositories.
- **Refactor direction**: Hold the repo-lock map as an Arc field on Swarm (or remove entries whose Arc strong_count is 1 after use).
- **Severity & priority**: Low · priority 12 · confidence 0.8
- **Status**: fixed

### `r4-complex-daemon-7` — Long single-purpose registry fn of repeated 4-line statements

- **Category**: Appropriate complexity
- **Pattern**: Long single-purpose registry fn of repeated 4-line statements
- **Location**: crates/overlord/src/daemon/compose.rs: boot_passes (lines 247-358)
- **Evidence**: 112 lines: 24 `passes.set(PassName::X, Box::new(Pass::new(Arc::clone(&exec))))` blocks, each rustfmt-expanded to 4-6 lines; `Arc::clone(&exec)` appears 10 times, with `super::boot::PassName::` prefix repeated 24 times. No branching except one `if telemetry_on()`.
- **Verification**: boot_passes (crates/overlord/src/daemon/compose.rs:247-358) is a flat registry of ~24 passes.set calls with repeated super::boot::PassName:: prefixes and Arc::clone(&exec). It is low-risk noise; a `use` import or local closure trims it without behaviour change.
- **Impact**: Mostly noise, flat and low risk; adding a pass is mechanical. The length hides the 3 distinct constructor shapes (Default, new(exec), new(nodes)).
- **Refactor direction**: `use super::boot::PassName::*`-style import (or a local `set` closure) and group the `exec`-taking passes in a small array of constructors; behaviour unchanged.
- **Severity & priority**: Low · priority 10 · confidence 0.7
- **Status**: fixed

### `r4-dead-web-2` — Exported hook with no caller outside its own module

- **Category**: Dead code and unused artifacts
- **Pattern**: Exported hook with no caller outside its own module
- **Location**: web/src/features/dock/DockProvider.tsx useDockCites (l.244-246; module doc l.7)
- **Evidence**: rg -w useDockCites over web/src, packages/ and plugin-sdk/ finds only DockProvider.tsx:7 (doc), 244-245 (definition) and 270 (the in-file caller). No other module or test imports it.
- **Verification**: useDockCites is exported at DockProvider.tsx:244. Its only caller is in the same file at line 270, and the module doc at line 7 lists it. No other module imports it. DockProvider.tsx is off-limits (open PR #175), so the fix is deferred and not safe to make now. This is surface hygiene, not a BUG.
- **Impact**: The `export` widens the dock's public hook surface with an entry point nobody uses, and the module doc lists it among the hooks consumers should pick from.
- **Refactor direction**: Drop the `export` (and its mention in the module doc) or inline it into its single in-file caller.
- **Severity & priority**: Low · priority 10 · confidence 0.85
- **Status**: deferred: held by #175

## Needs a human

- `r4-complex-daemon-4` — ci-main loses the restart pending flag, so a red main after its restart is never ticketed; ticket `ci-main-restart-pending-lost`.
- `r4-design-web-1` — `useCopy` and the follow-ups copy throw on a non-secure origin instead of showing the failure notice; ticket `quality-r4-minor-bugs`.
- `r4-state-daemon-7` — the process runner can report output after a run is marked done; ticket `quality-r4-minor-bugs`.
- `r4-react-arch-1` — the settings route has no loader, so intent preload fetches nothing; ticket `quality-r4-minor-bugs`.
- `r4-arch-daemon-1` — setting ids still live in three places; moving ~75 ids next to their features is a wide change worth its own ticket.
- `r4-arch-orch-4` — store writes still cascade into merge and watcher inside one transaction; lifting them changes the store API many callers use.

## Considered but not flagged

- `r4-arch-api-3` — crates/overlord/src/api/transcript.rs:1-4,19-22 (pub use crate::session_files::transcript::{RESULT_CUT, Role, Transcrip…: Re-export shim: transcript entry types reachable through both the HTTP layer and their owner. Refuted: The re-export at api/transcript.rs:19-22 is intentional and stated in its doc (api/transcript.rs:3-4: the API's modules reach the entry type through this one). The cited plugins/transcript.rs:11-12 imports Transcript, which is owned by api/transcript.rs, and Role/TranscriptEntry from their owner, so it shows no inversion. Removing the re-export needs a change to the generated, off-limits api/schema.rs:998.
- `r4-clarity-daemon-7` — crates/overlord/src/daemon/boot.rs:47,77 PassName::Todos; crates/overlord/src/daemon/compose.rs:282-285: Misleading name. Refuted: Vigie is the to-do service: its endpoints are /v1/todos (vigie/client.rs:54, verbs.rs:243), and vigie/reconcile.rs:138 documents LinksPass as 'The boot loop's `todos` pass'. The pass is gated on PanelFlag::Todos at reconcile.rs:129. The slot name PassName::Todos (boot.rs:48,77, compose.rs:283) therefore matches the feature it serves, and the name is not misleading.
- `r4-dead-daemon-3` — crates/overlord/src/vocab.rs profile_title (lines 342-349): Speculative code with no caller, kept alive under cfg(test). Refuted: vocab.rs:342-344 profile_title is #[cfg(test)] and is never compiled into production. Its doc comment states why it is kept: no reader calls it yet and its test holds the wording. The cost is a few lines of test-only code, with no production surface.
- `r4-react-core-4` — web/src/features/chat/useComposerDraft.ts useComposerDraft, lines 45-53: RC-04: mount Effect seeds parent state that a lazy initializer could hold. Refuted: The citations are not the composer's state: Composer.tsx:79/128 receives setCited from the page (useSessionChat in SessionChat.tsx:70, an off-limits file). They can already hold citations made before the composer mounts, and useComposerDraft.ts:46-53 deliberately merges the draft's citations ahead of them, as its doc comment states (l.26-28). A lazy initialiser in the composer cannot express that merge, and moving it to the page means editing off-limits SessionChat. The cost is one extra commit at mount, so this is intentional design, not a defect.
- `r4-state-api-4` — crates/overlord/src/api/dismissals.rs: static WRITING (l.17), writing() (l.19-21), dismiss / forget_cleared / write_dis…: Mutable global: one process-wide lock serialises every dismissals file of every state dir. Refuted: The process-wide WRITING mutex (api/dismissals.rs:17-21) is intentional and documented in the module doc (dismissals.rs:1-4: 'every write holds one process-wide lock, so no request's change is lost'), and the test concurrent_dismissals_all_land (l.106-125) exercises it. Contention on tiny panel-file writes is negligible and there is one StateDir per daemon, so the claimed cost is speculative; no real defect.
- `r4-state-daemon-6` — crates/overlord/src/footprint/ranked_for.rs: FootprintDoor.roots (l.55), root() (l.66-74): Process-lifetime cache never invalidated, including negative results. Refuted: footprint/ranked_for.rs:50-74 does cache roots, including None, with no eviction. The doc comment at l.50-51 states this is intentional: 'a request's cwd keeps its repository for the process's life: one git call per directory'. Re-asking on None or adding a TTL would change behaviour (more git calls, different results), so this is not a behaviour-preserving refactor; it is a design choice.
- `r4-state-node-1` — crates/overlord/src/upgrade/advise.rs: static CHECKED_SINCE_START (l.97-98), AdviseDeps::of (l.178), pass at l.198-201: Mutable global (process-wide static flag injected as a dependency). Refuted: The static at advise.rs:97-98 is the deliberate owner of process-lifetime state. upgrade_advise (handlers.rs:26) builds a new AdviseDeps on every cron job, so a per-deps flag would be reset every pass, and the doc comment says the first pass of the process always asks GitHub. The finding's evidence is wrong: the tests' store(false) at upgrade_cli.rs:296/317 resets the fixture's own Arc (upgrade_cli.rs:166), not the static. Moving the flag into JobDeps is possible but changes wiring across modules for no defect.
- `r4-state-node-3` — crates/overlord/src/node/link.rs: Links.mesh_relay (l.241, 363, uses 1228/1387/1396); node/follow.rs: Follow.announce s…: Same late-bound OnceLock pattern repeated on central link and follower. Refuted: Both OnceLocks close real construction cycles. CentralMeshRelay::install holds Weak<Links> and then calls links.set_mesh_relay (mesh_relay.rs:168-180). Follow.announce (follow.rs:376) captures the probe and uplink sender, which are built from follow's upgrade facts (run.rs:226-258). Each setter has exactly one production call site, and it runs before frames flow, so the 'silent drop when unwired' path is not reachable. The finding's claim of 5+ sites overcounts what was verified: only these two OnceLocks were checked; the setter-free sites were not.
- `r4-state-node-4` — crates/overlord/src/node/link.rs: Links.recorded (#[cfg(test)] field, l.244-246), record_frames (l.349-353), use at l.9…: Test-only state in a production struct. Refuted: The #[cfg(test)] field and branch (link.rs:245-246, 902-905) exist, but they are compiled out of release builds, so production layout and control flow are untouched. The hook is a documented test seam used by approval tests (approval/tests.rs:972, tests/prompt.rs:363). The proposed fix, a Box<dyn Fn> on the production struct, would add runtime indirection to every build to remove 3 lines that release builds never compile. That is a style preference, not a defect.
- `r4-state-orch-3` — crates/overlord/src/merge/slots/rows.rs SlotState::LIVE_SQL / LIVE_ATTACHED_SQL (lines 38-42); crates/overlord/src/merg…: Slot state names duplicated as SQL literals beside the SlotState enum. Refuted: The LIVE_SQL and LIVE_ATTACHED_SQL consts (merge/slots/rows.rs:38-42) are pinned to the enum by tests (tests/merge_slots.rs:1633 and 1654), so a missed state fails the tests instead of silently changing which slots are live. The queries.rs literals (lines 17, 41, 98, 108) sit in macro_rules! string macros that are spliced with concat! ('A macro so constants can splice it with concat!', queries.rs:12-13), where SlotState::as_str() cannot be used. Both are deliberate, so there is no real defect.
- `r4-state-rustlib-1` — crates/overlord-core/src/state.rs FORBIDDEN (l.132), StateDir::forbid (l.144), refuse_live (l.36-53): Mutable global. Refuted: FORBIDDEN exists and refuse_live reads it (crates/overlord-core/src/state.rs:37,132). It is a deliberate process-wide guard, and the doc says so: 'no path of the client opens the server's db or files by mistake' (state.rs:142-145). It is set only when own_process is true (crates/overlord/src/client.rs:179), so the claim that tests get poisoned is speculative. Moving the flag into the passed Env would stop covering code that builds a fresh Env::process(), so it would weaken the guard rather than preserve its behaviour.
- `r4-state-rustlib-4` — crates/overlord-core/src/http.rs HttpRoutes (l.64-130), HttpRoutes::serve (l.108); crates/overlord-core/src/env.rs Env …: Shared interior-mutable state inside a value type. Refuted: The shared Arc<Mutex<RouteTable>> is intentional, and its doc says why: 'One table is shared by every clone of the Env ... a fake started after a test built its environment still answers' (crates/overlord-core/src/http.rs:64-71). serve exists for that late registration (http.rs:106-111), while with() returns a separate table (http.rs:94-104). PartialEq documents its approximation (http.rs:131-137). Removing serve would force the testkit fakes to change how they start up, and the evidence shows no defect beyond the design choice.
