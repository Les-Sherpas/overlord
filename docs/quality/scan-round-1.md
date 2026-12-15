# Code quality scan — round 1

**Config**: target=`crates/*/src`, `web/src` · depth=thorough · focus=all · stack=react (react-core, react-architecture, react-tooling, web-platform) for `web/src`; no pack for Rust (generic categories) · find-model=`mimic/auto:medium` (28 reviewer sub-agents: 6 generic categories × 4 slices `rustlib`/`orch`/`daemon`/`web`, plus the 4 React lenses on `web`) · check-model=`mimic/auto:high` scout (34 checker sub-agents, one per batch of ≤9 findings) · exclude=generated (`routeTree.gen.ts`, `api/schema.rs`, `packages/api`, `openapi.json`, `tokens.css`), vendored, build outputs, lockfiles, test code (read as evidence only)

**Summary**: 147 findings confirmed (1 high / 60 medium / 86 low), 4 uncertain, 36 refuted in verification. No Critical finding.

**Fixed in this round's pull requests**: 85 fixed, 18 partly fixed, 42 deferred to the security tickets changing those files, 2 declined (the fix would change behaviour or is not a low-risk refactor).

**Coverage**: each reviewer had a bounded request budget, so each slice was covered by targeted reads on its largest and most-connected files plus pattern searches, not a line-by-line read; the next round re-scans the whole target.

**Deferred areas**: eight security tickets and two GitHub-credential tickets were changing code during this round; their coordinator (ticket `sec-quality-coordinator`) set the off-limits files. A finding whose fix needs one of them is marked `deferred: <ticket>` and stays open for a later round.

## Ranked findings

| rank | priority | severity | category | location | pattern | status |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 72 | high | Architecture coherence | crates/overlord/src/store/sessions.rs:745-803 (write_main, rename_session); crates/overlo… | Shotgun surgery / leaky abstraction: merge-slot lifecycle encoded as … (`arch-daemon-1`) | fixed (outside off-limits) |
| 2 | 62 | medium | Design principle adherence | crates/overlord-core/src/github.rs :: check_reads (L288-327), checks_of (L373-388), FAILE… | Duplicated logic (DRY) with drift (`design-rustlib-1`) | deferred: scoped-github-credential (overlord-core github.rs) |
| 3 | 60 | medium | Code clarity | crates/overlord/src/merge/slots.rs:320,357,366,403; crates/overlord/src/merge/train.rs:12… | Magic strings repeated (state sets inlined in SQL) (`clarity-orch-2`) | fixed (outside off-limits) |
| 4 | 58 | medium | Architecture coherence | crates/overlord/src/merge/slots.rs (2886 LOC; sections at lines 49-525, 526-645, 646-1123… | God module (mixed concerns) (`arch-orch-1`) | fixed |
| 5 | 58 | medium | Design principle adherence | crates/overlord/src/merge/slots.rs review_gate (L935-938), review_state (L968-978), revie… | Speculative feature (YAGNI): review gate that is always Required (`design-orch-1`) | fixed (behaviour-preserving variant) |
| 6 | 55 | medium | Architecture coherence | crates/overlord/src/store/tickets.rs:405-455 (assign → merge::slots::move_live_slots), :4… | Circular dependency: the storage layer (store/) calls up into domain … (`arch-daemon-2`) | partly fixed; rest deferred: sec-api-trust / sec-node-hardening |
| 7 | 55 | medium | Architecture coherence | crates/overlord-core/src/github.rs: gh_token (pub(crate), line 67), gh_read (private, ~44… | Incomplete abstraction: core::github owns gh account/token logic but … (`arch-rustlib-4`) | deferred: scoped-github-credential (gh token plumbing) |
| 8 | 55 | medium | Architecture coherence | web/src/lib/copy.ts:2; web/src/components/panel/actions.ts:5; web/src/components/ImageVie… | Layer inversion: shared lib/ and components/ depend on feature modules (`arch-web-1`) | fixed |
| 9 | 55 | medium | Code clarity | crates/overlord/src/supervisor/tickets.rs:141-170 (DueKind, as_str) and lines 363, 447, 4… | Magic strings: due/push kind literals repeated outside the enum that … (`clarity-daemon-1`) | fixed |
| 10 | 55 | medium | Appropriate complexity | crates/overlord/src/watcher/run.rs: pub async fn tick (l.80-246) | Long function, repeated early-return error ladder (`complex-daemon-2`) | fixed |
| 11 | 55 | medium | Appropriate complexity | web/src/features/table/DataTable.tsx:1169-1670 useDataTable | Long function / excessive parameter count (hook) (`complex-web-1`) | fixed |
| 12 | 55 | medium | Design principle adherence | crates/overlord/src/caller.rs:71 lock; cron/scheduler.rs:40; cron/index.rs:173; jobs/queu… | Duplicated Logic (DRY) (`design-daemon-1`) | partly fixed (rest deferred: see list) |
| 13 | 55 | medium | Design principle adherence | crates/overlord/src/cli/merge.rs live_slot (L96-110) vs crates/overlord/src/merge/slots.r… | Duplicated logic (DRY): live-slot lookup copied verbatim (`design-orch-2`) | deferred: sec-api-trust (cli/merge.rs) |
| 14 | 55 | medium | Design principle adherence | web/src/features/table/DataTable.tsx :: useDataTable (lines ~1169-1668) and module as a w… | SRP violation / Interface segregation gap (`design-web-1`) | fixed |
| 15 | 52 | medium | Architecture coherence | crates/overlord/src/merge/slots.rs ticket_id_of:530, ticket_label:543, slug_of_ticket:548… | Leaky ownership / shotgun surgery: ticket (`subjects`) reads owned by… (`arch-orch-2`) | partly fixed: lookups in store/tickets.rs (`ticket_*`), store/sessions.rs and s… |
| 16 | 50 | medium | Architecture coherence | crates/overlord/src/jobs/queue.rs:31-33 (imports cron::run, swarm::hooks::Hooks, telemetr… | Generic job-queue infrastructure contains feature logic and depends o… (`arch-daemon-4`) | partly fixed |
| 17 | 50 | medium | Architecture coherence | web/src/features/shell/PageHeader.tsx; web/src/features/shell/strip.ts | Shared page chrome owned by a feature, creating feature-level depende… (`arch-web-2`) | fixed |
| 18 | 50 | medium | Appropriate complexity | crates/overlord/src/reviewer/held.rs: work_on_held (l.182-, 9 params); watch_held (l.42-1… | Parameter count (suppressed lint) (`complex-daemon-4`) | fixed |
| 19 | 50 | medium | Appropriate complexity | crates/overlord/src/merge/slots.rs: fn plan (line 2223-2386) | Long function / nesting (`complex-orch-11`) | fixed |
| 20 | 50 | medium | Appropriate complexity | web/src/features/table/DataTable.tsx:753-1145 Toolbar | Long function / excessive parameter count (component) (`complex-web-2`) | fixed |
| 21 | 50 | medium | Design principle adherence | crates/overlord/src/tool_pins.rs:280-302 (numbers, at_least) and crates/overlord/src/doct… | Duplicated Logic (DRY) with divergent semantics (`design-daemon-2`) | partly fixed (shared loop; semantics kept apart, pinned) |
| 22 | 50 | medium | Design principle adherence | crates/overlord/src/merge/slots.rs (2886 lines): slot rows L232-460; ticket/session looku… | SRP violation: merge/slots.rs mixes persistence, review workflow, tic… (`design-orch-4`) | fixed |
| 23 | 48 | medium | Architecture coherence | crates/overlord-db/src/migrations.rs: cut_state/cut_call_markup (lines ~2625-2660), step … | Leaky abstraction / layering: shipped migration steps depend on live … (`arch-rustlib-1`) | deferred: sec-api-trust (overlord-db migrations.rs) |
| 24 | 45 | medium | Architecture coherence | web/src/features/table/DataTable.tsx (2039 LOC): Toolbar 753-1145, useDataTable 1169-1670… | God module: DataTable.tsx owns every table concern (`arch-web-4`) | fixed |
| 25 | 45 | medium | Code clarity | crates/overlord/src/supervisor/stagnation.rs:238-241, 254-266, 525, 541; processes/files.… | Time units and types carried in untyped f64/i64 with inconsistent fie… (`clarity-daemon-3`) | fixed except fields whose constructors are off-limits |
| 26 | 45 | medium | Appropriate complexity | crates/overlord/src/daemon/mod.rs: async fn serve (l.503-705) | Long function / mixed abstraction levels (`complex-daemon-1`) | deferred: sec-session-isolation (daemon/mod.rs serve) |
| 27 | 45 | medium | Appropriate complexity | crates/overlord/src/memory/recall.rs: pub async fn search (l.91-220) | High cyclomatic complexity, many sequential stages (`complex-daemon-5`) | fixed |
| 28 | 45 | medium | Appropriate complexity | web/src/features/table/DataTable.tsx:1865-2029 BodyRow, 201-315 HeaderCell, 633-753 Search | Long functions in one file (`complex-web-14`) | fixed |
| 29 | 45 | medium | Dead code | crates/overlord-core/src/errors.rs: one_of (lines 126-143); hand-written copies in crates… | Unreferenced export duplicated by hand-written copies (`dead-rustlib-1`) | fixed (one_of used, messages byte-identical) |
| 30 | 45 | medium | Dead code | web/src/components/ui/item.tsx (188 lines), message-scroller.tsx (127), field.tsx (224), … | Orphan files (only a story imports them) (`dead-web-1`) | fixed |
| 31 | 45 | medium | Design principle adherence | crates/overlord/src/merge/push_grants.rs (L29-450) vs crates/overlord/src/merge/admin_gra… | Duplicated logic (DRY): parallel admin-merge and protected-push grant… (`design-orch-3`) | deferred: sec-api-trust (merge admin/push grants) |
| 32 | 45 | medium | Design principle adherence | crates/overlord-core/src/state.rs (whole module: StateDir L109-193, time helpers timestam… | SRP violation: module mixing unrelated concerns (`design-rustlib-2`) | deferred: sec-guard-gaps + sec-session-isolation (overlord-core state.rs) |
| 33 | 45 | medium | State management | web/src/components/ui/use-mobile.ts::useIsMobile (lines 11-25); web/src/lib/media.ts::use… | Hand-rolled external-store subscription (RC-09) duplicating an existi… (`state-web-1`) | fixed |
| 34 | 40 | medium | Architecture coherence | crates/overlord/src/config/stored.rs:110-135 (WATCHERS_*, SWEEPER_*, TITLES_*, FOOTPRINT_… | Inconsistent ownership of settings: two conventions, and config depen… (`arch-daemon-3`) | deferred: sec-api-trust (config/stored.rs) |
| 35 | 40 | medium | Architecture coherence | web/src/features/dock/Dock.tsx:108-133 (BodyOf); web/src/features/dock/DockTabs.tsx:40-45… | Shotgun surgery: dock tab kinds dispatched by string literal in sever… (`arch-web-3`) | fixed |
| 36 | 40 | medium | Appropriate complexity | crates/overlord/src/merge/pass.rs: fn run (line 402-635) | Very long, deeply nested function (`complex-orch-3`) | fixed |
| 37 | 40 | medium | Appropriate complexity | crates/overlord-core/src/prompt_layer.rs: apply (l.212-~315) and delta (l.352-~455) | High cyclomatic complexity + long function (`complex-rustlib-3`) | fixed |
| 38 | 40 | medium | Appropriate complexity | web/src/features/chat/Composer.tsx:114-597 Composer | Long function / high parameter count (`complex-web-3`) | deferred: sec-api-trust (web/src/features/chat/**) |
| 39 | 40 | medium | Design principle adherence | web/src/features/cats/store.ts:7-28; web/src/features/reading/reading.ts:18-31; web/src/f… | Duplicated logic (DRY): hand-rolled external store (`design-web-2`) | fixed (listener scaffolding) |
| 40 | 40 | medium | State management | crates/overlord/src/config/settings.rs :: SLOTS, register_slot, slot, slots (lines 82-108) | Singleton with mutable state / hidden side effect (`state-daemon-1`) | deferred: sec-api-trust + sec-session-isolation (config/settings.rs, cli/mod.rs) |
| 41 | 40 | low | Dead code | crates/overlord/src/date_parse.rs: cursor_of (l.34), utc_day (l.40), utc_iso (l.49-77) | Unreferenced exports (left over from a removed feature) (`dead-daemon-1`) | fixed |
| 42 | 40 | low | Dead code | crates/overlord/src/rpc/mod.rs:13 (`pub mod fake;`), crates/overlord/src/rpc/fake.rs (625… | Test-only module compiled into the production binary (`dead-orch-1`) | fixed |
| 43 | 38 | medium | Architecture coherence | crates/overlord-core/src/state.rs (StateDir lines 109-195, time helpers 197-345, LogSink … | God module: core::state mixes five unrelated concerns and knows every… (`arch-rustlib-3`) | deferred: sec-guard-gaps + sec-session-isolation (overlord-core state.rs) |
| 44 | 38 | medium | Appropriate complexity | crates/overlord/src/date_parse.rs: pub fn date_parse (l.78-163) | High cyclomatic complexity parser (`complex-daemon-8`) | fixed |
| 45 | 38 | medium | Appropriate complexity | crates/overlord/src/swarm/pr_facts.rs: fn refresh_due_prs (line 398-619) | Very long, deeply nested function (`complex-orch-4`) | fixed |
| 46 | 38 | medium | Design principle adherence | crates/overlord/src/config/settings.rs:1-10 (module doc), 47-117 (Slot, SlotSource, SLOTS… | Speculative Feature (YAGNI) / hidden global registry (`design-daemon-3`) | deferred: sec-api-trust + sec-session-isolation (config/settings.rs, cli/mod.rs) |
| 47 | 35 | medium | Architecture coherence | crates/overlord/src/watcher/run.rs:23 (use crate::api::transcript::{Role, blob_dir, entri… | Inverted layering: daemon subsystems depend on the HTTP layer for non… (`arch-daemon-5`) | deferred: sec-api-trust (the fix moves code out of api/) |
| 48 | 35 | medium | Code clarity | crates/overlord-core/src/state.rs (hhmm l.210, iso l.242, iso_millis l.251, parse_ts l.27… | Inconsistent terminology / misleading module name: `state` (`clarity-rustlib-4`) | deferred: sec-guard-gaps + sec-session-isolation (overlord-core state.rs) |
| 49 | 35 | medium | Appropriate complexity | crates/overlord/src/processes/pass.rs: fn plan_queue (l.235-342) | High cyclomatic complexity / deep nesting (`complex-daemon-6`) | fixed |
| 50 | 35 | medium | Appropriate complexity | crates/overlord/src/tool_pins.rs: pub fn read (l.173-256) | High cyclomatic complexity parser (`complex-daemon-9`) | fixed |
| 51 | 35 | medium | Appropriate complexity | crates/overlord/src/merge/train.rs: fn register_carried (line 353-493) | Long function, 6 params (`complex-orch-12`) | fixed |
| 52 | 35 | medium | Appropriate complexity | web/src/features/chat/Transcript.tsx:201-491 Transcript | Long function / mixed concerns (`complex-web-4`) | deferred: sec-api-trust (web/src/features/chat/**) |
| 53 | 35 | medium | Design principle adherence | crates/overlord/src/upgrade/run.rs:1-1206 (non-test part) | SRP Violation (`design-daemon-4`) | deferred: sec-node-hardening (upgrade/**) |
| 54 | 35 | medium | Design principle adherence | crates/overlord-db/src/state/ (kinds.rs EntityTable L15-46 and Entity L49-75, fold.rs, pr… | Speculative generality (YAGNI): generic event-sourcing machinery for … (`design-rustlib-3`) | declined: collapsing the one-entity fact/shadow layer rewrites persisted-data c… |
| 55 | 35 | low | Dead code | crates/overlord/src/merge/train.rs:186 `carried_slots`, :1032 `trains_of`, :1490 `drop_me… | Unreferenced exports (merge train queries and mutators) (`dead-orch-3`) | fixed |
| 56 | 35 | low | Dead code | crates/overlord-core/src/github.rs: branch_pr (lines 476-494) | Production-unreachable function kept alive only by tests (`dead-rustlib-2`) | deferred: scoped-github-credential (overlord-core github.rs) |
| 57 | 30 | medium | Appropriate complexity | crates/overlord/src/swarm/dispatch.rs: async fn start (line ~500) | High parameter count (12) in swarm dispatch (`complex-orch-1`) | deferred: sec-session-isolation + sec-api-trust (swarm/dispatch.rs) |
| 58 | 30 | medium | Appropriate complexity | crates/overlord/src/swarm/stack.rs: fn problems_with (line 406-588) | Long function with deep nesting (`complex-orch-7`) | fixed |
| 59 | 30 | low | Architecture coherence | crates/overlord/src/swarm/assembly.rs:16,39-40 (tool_role); crates/overlord/src/cli/tools… | Inverted layering: a domain module depends on the CLI layer (`arch-orch-4`) | deferred: sec-node-hardening (cli/tools.rs) |
| 60 | 30 | low | Code clarity | crates/overlord/src/merge/slots.rs:530-600 (ticket_id_of, ticket_label, slug_of_ticket, t… | Inconsistent terminology (`clarity-orch-1`) | fixed outside off-limits files (`ticket_*` names; old names aliased for cli/mer… |
| 61 | 30 | low | Code clarity | crates/overlord-core/src/exec.rs: Ran::program_missing (l.222-227) vs spawn_error (l.317-… | Magic strings: a state read back by matching error message prefixes (`clarity-rustlib-2`) | deferred: sec-guard-gaps + sec-session-isolation (overlord-core exec.rs) |
| 62 | 30 | low | Code clarity | web/src/features/sessions/SessionsPage.tsx::SessionsPage/SESSIONS_VIEW (l.35-60); web/src… | Inconsistent terminology (`clarity-web-1`) | partly fixed |
| 63 | 30 | low | Appropriate complexity | crates/overlord/src/watcher/run.rs: fn skip (l.382, 9 params, allow(too_many_arguments));… | Parameter count + data clump (`complex-daemon-3`) | fixed |
| 64 | 30 | low | Dead code | crates/overlord/src/mimic/models_yml.rs: read_listed (l.124-145); crates/overlord/src/sec… | Production pub items referenced only from tests (`dead-daemon-7`) | partly fixed; read_listed deferred: sec-session-isolation |
| 65 | 30 | low | Dead code | crates/overlord/src/merge/slots.rs:363 `queue_slots`, :372 `slots_of_slug` | Unreferenced exports (merge slot queries) (`dead-orch-2`) | fixed |
| 66 | 30 | low | Dead code | crates/overlord-core/src/pyfloat.rs: float_or_null (lines 59-83), is_decimal (85-108), sk… | Unreferenced export with private helpers (`dead-rustlib-3`) | fixed |
| 67 | 30 | low | Dead code | crates/overlord-core/src/github.rs: open_prs (lines 518-547), OpenPrJson (505-512), OPEN_… | Unreferenced export (no caller anywhere, including tests) (`dead-rustlib-4`) | deferred: scoped-github-credential (overlord-core github.rs) |
| 68 | 30 | low | State management | crates/overlord-core/src/state.rs :: static FORBIDDEN (l.112), StateDir::forbid (l.124-12… | Mutable global (process-wide flag set after initialization) (`state-rustlib-1`) | deferred: sec-guard-gaps + sec-session-isolation (overlord-core state.rs) |
| 69 | 28 | medium | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: fn wire (line ~384) | High parameter count (12) + deep nesting in supervisor child wiring (`complex-orch-2`) | deferred: sec-session-isolation (rpc/supervisor) |
| 70 | 28 | medium | Appropriate complexity | crates/overlord/src/merge/train_pass.rs: fn settle_member (line 242-362) | Long function, 7 params (`complex-orch-13`) | fixed |
| 71 | 28 | low | Architecture coherence | crates/overlord/src/cli/merge.rs own_ticket:58-73, ticket_slug:76-86, orchestrator checks… | Business/authorization rules inside CLI handlers (feature envy) with … (`arch-orch-5`) | fixed (cli/review.rs part) |
| 72 | 25 | medium | Design principle adherence | crates/overlord/src/rpc/backend.rs trait Backend (L27-~205): node_of, nodes, links, place… | Interface segregation gap: Backend trait carries node-placement metho… (`design-orch-5`) | deferred: sec-node-hardening + sec-session-isolation (rpc Backend trait, sessio… |
| 73 | 25 | low | Architecture coherence | web/src/features/table/panelParts.tsx:22 (DockSlot); web/src/features/dock/Dock.tsx:28 | Misplaced component creating a dock<->table cycle (`arch-web-5`) | fixed |
| 74 | 25 | low | Architecture coherence | web/src/features/home/NeedsBand.tsx; web/src/features/home/NeedsYou.tsx:38 (AskRow); web/… | Shared ask widgets owned by the home feature, creating home<->workspa… (`arch-web-9`) | deferred: sec-api-trust (features/asks, chat/OwnerAsks.tsx) |
| 75 | 25 | low | Appropriate complexity | web/src/features/settings/roles/PartEditor.tsx:465-640 RuleRow (also BlockField 200-313, … | Long function (`complex-web-11`) | fixed |
| 76 | 25 | low | Dead code | crates/overlord/src/upgrade/release.rs: POLL_SECONDS (l.25-31) | Unreferenced exported constant (`dead-daemon-2`) | deferred: sec-node-hardening (upgrade/**) |
| 77 | 25 | low | Dead code | crates/overlord/src/mimic/config.rs: SETUP_DEFAULT_URL (l.25-26) | Unreferenced exported constant (`dead-daemon-3`) | deferred: sec-session-isolation (mimic/**) |
| 78 | 25 | low | Dead code | crates/overlord/src/merge/facts.rs:597 `overlap`; module doc facts.rs:5 | Superseded helper plus stale module doc (`dead-orch-4`) | fixed |
| 79 | 25 | low | Dead code | crates/overlord-core/src/http.rs: sse_json (lines 292-304) | Unreferenced export reachable only from its own tests (`dead-rustlib-6`) | fixed |
| 80 | 25 | low | Design principle adherence | web/src/features/usage/UsageForecast.tsx:18 :: useWidth vs web/src/lib/useWidth.ts:7 :: u… | Duplicated logic (DRY): element width hook (`design-web-3`) | fixed |
| 81 | 25 | low | react-core | web/src/features/chat/Composer.tsx:273-278; web/src/features/files/highlight/useHighlight… | RC-04 Effect used to reset or mirror state that render can derive (`react-core-3`) | partly fixed |
| 82 | 25 | low | State management | web/src/pwa.ts (lines 27-60); web/src/features/theme/colourTheme.ts (lines 26-60, 123-143… | Duplicated module-level store scaffolding (listener Set + notify + su… (`state-web-2`) | fixed (listener scaffolding) |
| 83 | 22 | low | Architecture coherence | crates/overlord/src/swarm/mod.rs:9-59 (54 `pub mod` lines); largest: part_edit.rs 1621, w… | Flat oversized module / unclear boundaries in swarm (`arch-orch-6`) | deferred: every sec-* ticket (moves swarm/ files they edit; coordinator: after … |
| 84 | 22 | low | Architecture coherence | crates/overlord-core/src/lib.rs (module list), crates/overlord-core/Cargo.toml (overlord-… | Low cohesion of the shared core crate: single-consumer daemon modules… (`arch-rustlib-5`) | deferred: sec-node-hardening (placement / node-proto) |
| 85 | 22 | low | Architecture coherence | web/src/features/inbox/columns.tsx:24; web/src/features/inbox/pickers.tsx:42 | File-level circular import (`arch-web-7`) | fixed |
| 86 | 22 | low | Code clarity | crates/overlord/src/lavish/runtime.rs:574, 582, 620 (also Timing::default 62-65); jobs/qu… | Magic numbers: inline Durations and divisors that control behaviour (`clarity-daemon-4`) | partly fixed (everything but upgrade/queue.rs) |
| 87 | 22 | low | Code clarity | crates/overlord-core/src/exec.rs: Ran::program_missing (l.225), cannot_start (l.307), Fak… | Magic numbers and strings: exit code 127 as an unnamed literal (`clarity-rustlib-1`) | deferred: sec-guard-gaps + sec-session-isolation (overlord-core exec.rs) |
| 88 | 22 | low | Code clarity | web/src/features/dock/DockProvider.tsx:141,184 (focus.n); web/src/features/settings/roles… | Cryptic name with overloaded meaning (`clarity-web-2`) | fixed (DockProvider part only) |
| 89 | 22 | low | Appropriate complexity | crates/overlord-core/src/http.rs: HttpClient::raw, bytes, send, exchange (l.487-560), sen… | High parameter count / data clump (`complex-rustlib-2`) | partly fixed (data clump declined: public signature change) |
| 90 | 22 | low | Appropriate complexity | web/src/features/dock/DockTabs.tsx:55-321 DockTabs (closeTab at 85-111, effect at ~70-83) | Long function / many decision points (`complex-web-5`) | fixed |
| 91 | 22 | low | Design principle adherence | crates/overlord-core/src/http.rs :: client::HttpClient::{json, request, raw, bytes, send}… | Unnecessary indirection (KISS): overlapping request entry points and … (`design-rustlib-4`) | partly fixed (reply-type/entry-point merge declined: public API reshaping) |
| 92 | 22 | low | Design principle adherence | web/src/features/settings/roles/RolesPane.tsx:49 :: sessionsWord and web/src/features/set… | Duplicated logic (DRY): count pluralisation (`design-web-4`) | fixed |
| 93 | 22 | low | react-core | web/vite.config.ts:59 (compiler on); candidates in features/chat/SessionChat.tsx:99,108; … | RC-18 manual memoisation left with React Compiler on (`react-core-2`) | partly fixed |
| 94 | 22 | low | react-tooling | web/src/features/plugins/kit/bridgeCore.ts: install() lines 144, 153, 158-160, 171; settl… | Rule 5 (type escape hatches) / rule 4 (unchecked boundary data): doub… (`react-tooling-1`) | fixed |
| 95 | 22 | low | State management | crates/overlord/src/merge/train.rs: train_of_slot (lines 1087-1131), train_for_slot (1135… | Hidden side effects (read-named function that writes) (`state-orch-1`) | fixed |
| 96 | 22 | low | State management | web/src/lib/storage.ts::useStoredList (38-50), useStoredSizes (56-72), usePersistedFlag (… | localStorage-backed hooks hold per-instance useState copies, inconsis… (`state-web-3`) | fixed |
| 97 | 22 | low | web-platform | web/src/features/chat/Message.tsx:50-62 (said) and :100; also web/src/features/files/File… | Intl date formatter rebuilt per call inside a per-message render path… (`web-platform-1`) | fixed |
| 98 | 20 | medium | Appropriate complexity | crates/overlord/src/swarm/waiting_on.rs: fn merge_fact (line 467-664) | Very long, high-branching function with many params (`complex-orch-5`) | fixed |
| 99 | 20 | medium | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: fn launch (line 174-381) | Long function, deep nesting (`complex-orch-8`) | deferred: sec-session-isolation (rpc/supervisor) |
| 100 | 20 | low | Architecture coherence | crates/overlord/src/merge/slots.rs is_orchestrator:42, profile_name:598, orchestrator_nam… | Misplaced ownership: session-store reads (orchestrator identity) impl… (`arch-orch-8`) | fixed |
| 101 | 20 | low | Architecture coherence | crates/overlord-core/src/exec.rs FakeExec (line 686), crates/overlord-core/src/clock.rs F… | Test doubles shipped in the production library while a test-kit crate… (`arch-rustlib-6`) | partly fixed (FakeExec deferred: sec-guard-gaps + sec-session-isolation, exec.r… |
| 102 | 20 | low | Architecture coherence | web/src/features/settings/SectionPane.tsx:27; web/src/features/settings/roles/RolesPane.t… | File-level circular import (`arch-web-6`) | fixed |
| 103 | 20 | low | Code clarity | crates/overlord/src/store/tickets.rs:2, 161-171 (no_subject), 355, 509; store/sessions.rs… | Inconsistent terminology: ticket vs subject (and worker vs session) (`clarity-daemon-2`) | declined: behaviour change (the ticket/subject wording is user-visible and pinn… |
| 104 | 20 | low | Code clarity | crates/overlord/src/swarm/alerts.rs:616-635 (current_alerts) | Misleading name: query function whose flag turns on writes (`clarity-orch-3`) | fixed (API callers untouched) |
| 105 | 20 | low | Appropriate complexity | crates/overlord/src/sweeper/pass.rs: pub async fn sweeper_pass (l.101-222) | Long function, linear stages with early exits (`complex-daemon-7`) | fixed |
| 106 | 20 | low | Appropriate complexity | crates/overlord/src/merge/attach.rs: fn attach_pr (line 267-431); crates/overlord/src/mer… | Long function (`complex-orch-15`) | fixed (land only) |
| 107 | 20 | low | Appropriate complexity | web/src/features/memory/MemoryPage.tsx:222-463 MemoryPage | Long function (`complex-web-8`) | fixed |
| 108 | 20 | low | Appropriate complexity | web/src/features/inbox/InboxPage.tsx:83-301 InboxPage | High parameter count (`complex-web-9`) | fixed |
| 109 | 20 | low | Dead code | crates/overlord/src/mesh.rs: Mesh::with_timeouts (l.359-363), Timeouts (l.49-60) | Unreferenced builder method / configuration never applied (`dead-daemon-6`) | deferred: sec-session-isolation + sec-api-trust (mesh.rs) |
| 110 | 20 | low | Dead code | crates/overlord/src/swarm/rules.rs:191 `replace_rule` (and `rule_spans` :41, whose only p… | Pub function reached only from tests (and the module doc claims a use) (`dead-orch-8`) | fixed |
| 111 | 20 | low | Dead code | crates/overlord-core/src/ids.rs: pad_id (lines 64-68) and ID_SLOT (line 13) | Unreferenced export reachable only from its own tests (`dead-rustlib-7`) | fixed |
| 112 | 20 | low | Design principle adherence | crates/overlord/src/cli/merge.rs lock (L54-56), cli/config.rs (L34), cli/subject.rs (L35)… | Duplicated logic (DRY): poison-tolerant db `lock` helper redefined pe… (`design-orch-6`) | partly fixed (rest deferred: see list) |
| 113 | 20 | low | Design principle adherence | web/src/features/sessions/NowLine.tsx:14, web/src/features/sessions/TicketHistory.tsx:63,… | Duplicated logic (DRY): no-image Markdown component (`design-web-5`) | fixed |
| 114 | 20 | low | react-architecture | web/src/pwa.ts:179 (getApiUpgrade direct call; import at line 6) | Rule 3: a resource that has a query-options factory is read with a ra… (`react-arch-2`) | fixed |
| 115 | 20 | low | State management | crates/overlord/src/omp.rs :: READY, ready(), refresh_readiness() (lines 224-247) | Mutable global read through a no-parameter function (`state-daemon-2`) | deferred: sec-session-isolation (omp.rs) |
| 116 | 18 | medium | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: fn on_frame (line 773-892) | Deeply nested frame dispatcher with 6 params (`complex-orch-9`) | deferred: sec-session-isolation (rpc/supervisor) |
| 117 | 18 | low | Architecture coherence | web/src/features/artifacts/ArtifactCite.tsx:6-7; web/src/features/artifacts/ArtifactPanel… | Bidirectional feature coupling chat<->artifacts (`arch-web-11`) | deferred: sec-api-trust (web/src/features/chat/**) |
| 118 | 18 | low | Code clarity | crates/overlord/src/supervisor/tickets.rs:285-288 (Row.m_state, m_note, m_slot_no), 359-5… | Cryptic names: Row columns prefixed `m_` and single-letter bindings f… (`clarity-daemon-6`) | fixed (store/tickets.rs and prompts/store.rs parts) |
| 119 | 18 | low | Code clarity | crates/overlord/src/merge/slots.rs:228-283 (COLUMNS, slot_row) | Magic numbers: positional column indices (`clarity-orch-5`) | fixed |
| 120 | 18 | low | Code clarity | crates/overlord-core/src/exec.rs:2,21,24,82,230; crates/overlord-core/src/lib.rs:1; crate… | Misleading names: comments that define items by pointing to removed T… (`clarity-rustlib-3`) | partly fixed: every stale doc outside exec.rs; exec.rs deferred: sec-guard-gaps… |
| 121 | 18 | low | Code clarity | web/src/features/inbox/TodoPanel.tsx:62 (r: TodoRow); web/src/features/sessions/TicketPan… | Cryptic names (single-letter component props for domain objects) (`clarity-web-3`) | fixed |
| 122 | 18 | low | Appropriate complexity | crates/overlord/src/pins.rs: fn inferred (l.834-914); crates/overlord/src/reviewer/reques… | High cyclomatic complexity (`complex-daemon-13`) | fixed (pins.rs, reviewer/requests.rs; ci_main/pass.rs was out of package and ov… |
| 123 | 18 | low | Dead code | crates/overlord/src/merge/slots.rs:1116 `ask_review_of_pr` | Pub function reached only from tests (`dead-orch-7`) | fixed |
| 124 | 18 | low | react-core | web/src/features/table/DataTable.tsx:1 ("use no memo"); components ResizeHandle:352, Sear… | RC-19 whole-file compiler opt-out covers components that do not touch… (`react-core-4`) | fixed |
| 125 | 18 | low | react-tooling | web/src: features/notify/useCountdown.ts:40,44; features/shell/Shell.tsx:38; features/cha… | Rule 20 (never silence exhaustive-deps): suppression used as a patter… (`react-tooling-2`) | partly fixed |
| 126 | 18 | low | State management | web/src/features/chat/Composer.tsx lines ~246-256 (mount effect merging kept.cited) and ~… | State reset and state seeding done in Effects (RC-04 / RC-07) in Comp… (`state-web-6`) | deferred: sec-api-trust (web/src/features/chat/**) |
| 127 | 15 | medium | Appropriate complexity | crates/overlord/src/swarm/waiting_on.rs: fn one (line 272-441) | Long function, 7 params, repeated parameter clump (`complex-orch-6`) | fixed |
| 128 | 15 | low | Architecture coherence | web/src/routes/enroll.tsx (318 LOC); web/src/routes/login.tsx (181 LOC) | Inconsistent page placement: full pages inside route files (`arch-web-10`) | fixed |
| 129 | 15 | low | Code clarity | crates/overlord/src/merge/slots.rs:943-2570 (s: &Slot), crates/overlord/src/merge/land.rs… | Cryptic, inconsistent single-letter parameter names (`clarity-orch-4`) | fixed in merge/ except merge/pass.rs (github-app-overlordd is changing it) |
| 130 | 15 | low | Code clarity | crates/overlord/src/swarm/rebrief.rs:275-282,467,472 (deliver_brief); crates/overlord/src… | Boolean trap: positional bool arguments and bool tuples (`clarity-orch-6`) | partly fixed: deliver_brief, role_stack_state and optional_string take named ty… |
| 131 | 15 | low | Appropriate complexity | web/src/features/settings/Row.tsx:82-352 Row | Long function / ternary-heavy render (`complex-web-6`) | fixed |
| 132 | 15 | low | Appropriate complexity | web/src/features/chat/SessionChat.tsx:39-319 SessionChat | Long function / mixed concerns (`complex-web-7`) | deferred: sec-api-trust (web/src/features/chat/**) |
| 133 | 15 | low | Appropriate complexity | web/src/features/settings/McpServers.tsx:311-499 AddServerDialog; web/src/features/usage/… | Long function (`complex-web-12`) | partly fixed |
| 134 | 15 | low | Dead code | crates/overlord/src/config/row.rs: When::is_not (l.438-443) | Unreferenced public constructor (`dead-daemon-4`) | deferred: sec-api-trust (config/row.rs) |
| 135 | 15 | low | Dead code | crates/overlord/src/watcher/calibration.rs: since_start (l.89-92) | Unreferenced public method (`dead-daemon-5`) | fixed |
| 136 | 15 | low | Dead code | crates/overlord/src/lib.rs: crate doc (l.1-6) | Stale module references in crate doc (`dead-daemon-8`) | fixed |
| 137 | 15 | low | Dead code | crates/overlord/src/swarm/parts.rs:479 `BY_MIGRATION` | Unreferenced constant duplicated as SQL literals (`dead-orch-5`) | deferred: sec-api-trust (swarm/parts.rs) |
| 138 | 15 | low | Dead code | crates/overlord/src/merge/slots.rs:104 `SlotState::has_pr` | Unreferenced method (`dead-orch-6`) | fixed |
| 139 | 15 | low | Design principle adherence | crates/overlord/src/upgrade/run.rs:151-164 settle | Unnecessary Indirection (KISS) (`design-daemon-6`) | deferred: sec-node-hardening (upgrade/**) |
| 140 | 15 | low | react-tooling | web/biome.jsonc: overrides[0] (`"includes": ["src/lib/fuzzy.ts"]`, noNonNullAssertion off) | Rule 5 / lint hygiene: stale lint override pointing at a file that no… (`react-tooling-3`) | fixed |
| 141 | 12 | low | Code clarity | crates/overlord/src/daemon/boot.rs:21-22 (SNAPSHOT_SECONDS), uses at 205, 261, 304-305, 3… | Misleading constant name (`clarity-daemon-5`) | deferred: sec-session-isolation (daemon/boot.rs) |
| 142 | 12 | low | Code clarity | web/src/features/chat/turn.ts:13 spanOf; web/src/features/settings/VaultPane.tsx:45-60 ti… | Inconsistent naming of duration formatters (`clarity-web-4`) | deferred: sec-api-trust (chat/turn.ts; VaultPane is secrets settings) |
| 143 | 12 | low | Appropriate complexity | crates/overlord/src/merge/ci_red.rs: fn tell_red_checks (line 167-304) | Long function, 6 params (`complex-orch-14`) | fixed |
| 144 | 12 | low | Design principle adherence | crates/overlord/src/config/daemon.rs:230-238 Mode0600; crates/overlord/src/plugins/grants… | Speculative Feature (YAGNI) (`design-daemon-7`) | fixed (grants.rs only) |
| 145 | 10 | low | Code clarity | crates/overlord/src/swarm/checkout_guard.rs:101-103 (alert_body) | Magic number repeated (`clarity-orch-8`) | fixed |
| 146 | 8 | low | Code clarity | crates/overlord/src/swarm/set_model.rs:80-87 (py_repr, py_repr_pid) and uses at 392, 564-… | Names describing port origin rather than intent (`clarity-orch-7`) | fixed |
| 147 | 6 | low | Dead code | web/src/env.ts: EnvSchema; features/theme/colourTheme.ts: KeepRefusal, ColourThemes; feat… | Unreferenced exported types and constants (`dead-web-4`) | fixed |

### One defect, several lenses

- `arch-daemon-1` (live merge-slot states and slot-lifecycle SQL outside merge/) also reported as `clarity-orch-2`.
- `arch-orch-1` (merge/slots.rs god module) also reported as `design-orch-4`.
- `arch-orch-2` (ticket lookups owned by merge/) also reported as `clarity-orch-1`.
- `arch-web-4` (DataTable.tsx owns every table concern) also reported as `design-web-1`, `complex-web-1`, `complex-web-2`, `complex-web-14`, `react-core-4`.
- `arch-web-3` (dock tab kinds dispatched by string literal) also reported as `complex-web-5`.
- `design-daemon-1` (private poison-tolerant lock helper copied per module) also reported as `design-orch-6`.
- `arch-rustlib-3` (overlord-core state.rs mixes concerns) also reported as `design-rustlib-2`, `clarity-rustlib-4`.
- `design-daemon-3` (settings slot registry) also reported as `state-daemon-1`.
- `design-rustlib-4` (HttpClient overlapping entry points) also reported as `complex-rustlib-2`.
- `state-web-2` (hand-rolled listener-set stores) also reported as `design-web-2`.

## Findings in detail

### `arch-daemon-1` — Shotgun surgery / leaky abstraction: merge-slot lifecycle encoded as raw SQL outside merge/

- **Category**: Architecture coherence
- **Pattern**: Shotgun surgery / leaky abstraction: merge-slot lifecycle encoded as raw SQL outside merge/
- **Location**: crates/overlord/src/store/sessions.rs:745-803 (write_main, rename_session); crates/overlord/src/store/task_links.rs:300-400 (adopt_repo, move_slot), :500-520 (open_link_sql!); crates/overlord/src/store/tickets.rs:491 (MERGED_TS_SQL); crates/overlord/src/pins.rs:626-645 (pr_settled); crates/overlord/src/supervisor/tickets.rs:546-572 (rows); crates/overlord/src/reviewer/requests.rs:856-860
- **Evidence**: The live-slot predicate `state IN ('ordered','preparing','ready','called','expired')` is spelled out literally in 9 places across 7 files: merge/slots.rs:357,403, merge/train.rs:1240, store/sessions.rs:801, store/task_links.rs:319, supervisor/tickets.rs:571, swarm/reconcile.rs:96, swarm/self_close.rs:45. merge/slots.rs already has `live_slots()`, but nothing exposes the predicate as a constant. The rule for a settled pull request, `q.state='merged' OR (q.state='cancelled' AND EXISTS merge_event kind='closed-outside')`, is duplicated word for word in store/task_links.rs:506-509 (open_link_sql!) and pins.rs:633-636. Modules outside merge/ write merge's tables directly: `UPDATE merge_slot SET session` (store/sessions.rs:800), `UPDATE merge_train SET driver` (store/sessions.rs:745), `UPDATE merge_slot SET repo` and the merge_train/merge_train_member updates (store/task_links.rs:394-400), `UPDATE merge_slot SET reviewer=NULL` (reviewer/requests.rs:856). Outside merge/ and api/, 26 non-test files reference merge_slot/merge_event/merge_train (rg count).
- **Verification**: The live-slot predicate `state IN ('ordered','preparing','ready','called','expired')` appears literally 8 times in 7 files: merge/slots.rs:357,403, merge/train.rs:1240, store/sessions.rs:801, store/task_links.rs:319, supervisor/tickets.rs:571, swarm/reconcile.rs:96 and swarm/self_close.rs:45. The finding said 9; the actual count is 8. The 'settled PR' subquery is repeated word for word in pins.rs:633-636 and in task_links.rs:506-509 (open_link_sql!). store/sessions.rs:800 and :749 write merge_slot and merge_train directly. Adding a slot state therefore means editing 5+ files in different subsystems with no compiler help, which is why I kept high.
- **Impact**: Adding or renaming a slot state, or changing what counts as merged or closed, means editing 7+ files in 5 subsystems with no compiler help. Any copy that is missed silently miscounts live slots (tickets wrongly treated as idle or closable, a rename that leaves slots on the old session).
- **Refactor direction**: Make merge/slots.rs the owner of the merge_slot schema rules. Export `LIVE_STATES_SQL`, `QUEUE_STATES_SQL` and a `settled_pr_sql!` fragment (or a `SlotState::LIVE` list that renders the IN clause), and splice them where the literals sit today. Move the cross-table writes (session rename, repo move, reviewer clear) into merge::slots / merge::train functions that store and reviewer call inside their existing transactions, as store/tickets.rs already does with merge::slots::move_live_slots.
- **Severity & priority**: High · priority 72 · confidence 0.85
- **Status**: fixed (outside off-limits)

### `design-rustlib-1` — Duplicated logic (DRY) with drift

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift
- **Location**: crates/overlord-core/src/github.rs :: check_reads (L288-327), checks_of (L373-388), FAILED (L363-370); also crates/overlord/src/ci_main/github.rs :: CheckState::parse_run (L52-63) and crates/overlord/src/ci_main/actions.rs :: failed (L37-44)
- **Evidence**: The GitHub check-conclusion classification is written four times. In overlord-core/github.rs, `check_reads` and `checks_of` each classify a verdict on their own (`FAILED.contains` plus `matches!(.., "SUCCESS" | "NEUTRAL" | "SKIPPED")`, a literal repeated at L295 and L382), and the 'is a check run' test `status.is_some_and(|s| !s.is_empty())` is repeated in item_verdict, is_queued and check_reads. ci_main/github.rs:58-60 and ci_main/actions.rs:42 each keep their own failure list. The lists already disagree: core's FAILED lacks `STALE`, so a STALE check reads Pending in `checks_of`/`ci_of`, while ci_main reports it as a Failure. Core counts `ERROR` as failed; ci_main::parse_run does not list it. There are also two separate `CheckState` enums: core github::CheckState {Pass, Fail, Pending} and ci_main::github::CheckState {Pending, Success, Failure, Error}.
- **Verification**: The drift is real. core github.rs:363-370 FAILED has no STALE, so check_reads (L294-300) and checks_of (L381-383) read STALE as Pending, while ci_main/github.rs:58-60 parse_run and ci_main/actions.rs:42 read it as Failure. The SUCCESS|NEUTRAL|SKIPPED literal appears at L296 and L382. The ERROR claim is weak: ci_main maps a status ERROR through parse_status (L48) and red() treats it as red. This is duplicated classification in 4 places with one confirmed drift, so medium, not high: nothing crashes or loses data.
- **Impact**: The same PR can show red CI in ci_main and pending CI in the merge/PR views. Each new GitHub conclusion has to be added in 3-4 places, and the lists have already drifted apart.
- **Refactor direction**: Give overlord-core::github a single `pub fn conclusion_state(verdict: &str) -> CheckState` backed by one FAILED and one PASSED const. Choose STALE's state there once. Have checks_of reduce over `check_reads(rollup)` states instead of classifying again, and make ci_main/github.rs parse_run and ci_main/actions.rs failed call the core function (after `to_ascii_uppercase`). Add a private `is_check_run(item)` helper for the status test that is repeated three times.
- **Severity & priority**: Medium · priority 62 · confidence 0.8
- **Status**: deferred: scoped-github-credential (overlord-core github.rs)

### `clarity-orch-2` — Magic strings repeated (state sets inlined in SQL)

- **Category**: Code clarity
- **Pattern**: Magic strings repeated (state sets inlined in SQL)
- **Location**: crates/overlord/src/merge/slots.rs:320,357,366,403; crates/overlord/src/merge/train.rs:1240; crates/overlord/src/swarm/reconcile.rs:96,306; crates/overlord/src/swarm/self_close.rs:45
- **Evidence**: `state IN ('ordered','preparing','ready','called','expired')` is written out literally in slots.rs:357, slots.rs:403, train.rs:1240, reconcile.rs:96 and self_close.rs:45, with variants ('preparing','ready','called','expired') at slots.rs:320 and ('ordered','preparing','ready','called') at slots.rs:366. The same set is defined once in Rust as SlotState::is_live (slots.rs:91-101) with SlotState::as_str providing the spellings, but no SQL fragment is derived from it.
- **Verification**: The live-state list `('ordered','preparing','ready','called','expired')` is written literally in slots.rs:357,403, train.rs:1240, reconcile.rs:96, self_close.rs:45, store/sessions.rs:801, store/task_links.rs:319 and supervisor/tickets.rs:571. Subsets appear at slots.rs:320,366 and tickets.rs:615. None of them is derived from SlotState::is_live (slots.rs:91-101), so this is real duplication across 6+ files. The copies in frozen migrations.rs and in guard/facts.rs:135 (deferred: sec-guard-gaps) must stay as they are; the runtime query sites are safe to centralise.
- **Impact**: Adding or renaming a slot state requires finding every literal list across 4 files; a missed one silently makes a slot invisible to reconcile/self-close/train checks while is_live says it is live.
- **Refactor direction**: Expose named SQL fragments next to SlotState (e.g. `pub const LIVE_STATES_SQL: &str = "('ordered','preparing','ready','called','expired')"`, built or unit-tested against SlotState::is_live/as_str) and interpolate them in each query; name the two variant subsets too.
- **Severity & priority**: Medium · priority 60 · confidence 0.9
- **Status**: fixed (outside off-limits)

### `arch-orch-1` — God module (mixed concerns)

- **Category**: Architecture coherence
- **Pattern**: God module (mixed concerns)
- **Location**: crates/overlord/src/merge/slots.rs (2886 LOC; sections at lines 49-525, 526-645, 646-1123, 1124-2013, 2014-2183, 2184-2463, 2464-2627, 2628-2886)
- **Evidence**: One file holds the slot row type and SQL (Slot, slot_row, slots_where), the event log (event/count_events), ticket lookups on `subjects`, orchestrator identity, review verdict storage and delta bases (record_verdict, delta_base, reassign_reviewer), the review gate (counted_verdict, review_state, ask_review), the state transitions (order/attach/refresh/call/revoke/waive/extend), settlement (settle), the ordering plan (plan, ~240 LOC), JSON/text views (slot_json, slot_line) and async notices (tell_orchestrator, tell_slots_moved, tell_holder, tell_trains_ended_by_rename). Its header comment already enumerates 'the review gate lives here too'. It is imported by about 20 sibling files (callable, pass, land, attach, train, swarm/status, swarm/links, swarm/waiting_on, cli/merge, cli/review, guard/facts).
- **Verification**: crates/overlord/src/merge/slots.rs is 2886 lines. Its `// ----` markers sit at 527 (tickets), 595 (who calls), 641 (verdicts), 923 (review gate), 1124 (transitions), 2014 (settling), 2184 (plan), 2464 (views) and 2628 (notices), and the file mixes SQL rows, review storage, planning, views and async notices. More than 20 files import merge::slots (cli/merge.rs, swarm/status.rs, store/tickets.rs, reviewer/requests.rs and others). This fits medium (2+ unrelated concerns), not high.
- **Impact**: Any change to reviews, planning, views or notices edits and merge-conflicts in the same 2.9k-line file. Persistence code and async notification code, which need different test seams, cannot be tested apart. Every other merge module depends on the whole surface.
- **Refactor direction**: Split slots.rs into a slots/ module directory by the existing // ---- section markers: rows+events, reviews (verdicts, delta base, gate), transitions, settle, plan, views, notices. Re-export the current public names from slots/mod.rs first so callers do not change in the same step.
- **Severity & priority**: Medium · priority 58 · confidence 0.85
- **Status**: fixed

### `design-orch-1` — Speculative feature (YAGNI): review gate that is always Required

- **Category**: Design principle adherence
- **Pattern**: Speculative feature (YAGNI): review gate that is always Required
- **Location**: crates/overlord/src/merge/slots.rs review_gate (L935-938), review_state (L968-978), review_label (L981-1001); crates/overlord/src/merge/policy.rs ReviewGate (L174-177)
- **Evidence**: `pub fn review_gate(_db: &Db, _key: &str, _repo: &str) -> Result<ReviewGate, Error> { Ok(ReviewGate::Required) }`: all three parameters are unused and the result is constant. Outside tests, `ReviewGate::None` is only matched (slots.rs L969, L985) or serialized in a policy.rs test (L333), never produced. Yet `review_gate(` is called 15 times across 10 files (cli/merge.rs, merge/attach.rs, callable.rs, followup.rs, land.rs, pass.rs, slots.rs, swarm/links.rs, swarm/status.rs, swarm/waiting_on.rs), and the `gate` value is threaded through review_state, review_label and ask_review.
- **Verification**: crates/overlord/src/merge/slots.rs:936-938 ignores all three parameters and always returns `Ok(ReviewGate::Required)`. Outside tests nothing produces ReviewGate::None (policy.rs:174 defines it; it is matched at slots.rs:969/985). ReviewState::None is still matched at callable.rs:258, land.rs:423, slots.rs:1784 and waiting_on.rs:615, so those branches are dead. There are 14 non-test call sites across 10 files.
- **Impact**: Every caller pays for a fallible database call and an extra parameter that never changes anything. The `ReviewGate::None` branches ("none" label, `ReviewState::None`) are dead code that readers must still reason about. A real per-repository gate would have to change all 15 sites anyway.
- **Refactor direction**: Remove `review_gate` and the `gate` parameter from review_state, review_label and ask_review. Drop `ReviewGate::None`, `ReviewState::None` and the "none" label branch. Reintroduce a gate only when a setting actually produces a non-required value.
- **Severity & priority**: Medium · priority 58 · confidence 0.9
- **Status**: fixed (behaviour-preserving variant)

### `arch-daemon-2` — Circular dependency: the storage layer (store/) calls up into domain subsystems that depend on it

- **Category**: Architecture coherence
- **Pattern**: Circular dependency: the storage layer (store/) calls up into domain subsystems that depend on it
- **Location**: crates/overlord/src/store/tickets.rs:405-455 (assign → merge::slots::move_live_slots), :484,519-520,590 (watcher::store::pause/finalize/forget); crates/overlord/src/store/sessions.rs:21-22,734 (merge::train::end_trains_shadowed_in); crates/overlord/src/store/workspaces.rs:11-14,88,142,174 (hindsight::bank::bank_id, role_models::lead_selector/write_lead_selector, merge::slots::Slot, merge::train::Train); crates/overlord/src/store/asks.rs:25 (rpc::backend::AskSink)
- **Evidence**: Counts of `crate::X` references: store → merge 10, watcher 4, swarm 2, rpc 1, role_models 1, hindsight 1. Each target depends back on store: merge/slots.rs 11 refs, watcher/store.rs 15, role_models 2, hindsight 1. That makes store↔merge, store↔watcher, store↔role_models and store↔hindsight cycles. Return types of store functions are merge types (`Result<Vec<(Train, Vec<Slot>)>, Error>` in store/sessions.rs:713 and store/workspaces.rs:161; `Assigned.moved_slots: Vec<merge::slots::MovedSlot>` in store/tickets.rs:408).
- **Verification**: store imports merge (sessions.rs:21-22,734; workspaces.rs:12-13; tickets.rs:408,421,454), watcher (tickets.rs:484,519-520,590), role_models and hindsight (workspaces.rs:11,14), and rpc (asks.rs:25). merge/slots.rs:37-38,488,592,1220 and watcher/store.rs:22-23 import store back, so the module cycles are real. They are maintenance cost, not a runtime risk. Lifting the orchestration out of store keeps behaviour as long as each caller keeps its single transaction.
- **Impact**: store cannot be read, tested or changed as the 'records of who exists' layer (lib.rs doc) on its own. Ticket and session lifecycle rules (slots follow a ticket, trains end on a rename, a watcher pauses on close) are split between store and the subsystems, so a change to merge or watcher semantics reaches back into store's code.
- **Refactor direction**: Keep store at pure row I/O and move the orchestration one level up. A ticket service (e.g. swarm or a `tickets` facade) wraps `db.atomically` and calls store::tickets::assign_row, then merge::slots::move_live_slots, then watcher::store::pause, and returns the composite result. Do the same for write_main/init_workspace. Store then has no `use crate::merge|watcher|role_models|hindsight`.
- **Severity & priority**: Medium · priority 55 · confidence 0.75
- **Status**: partly fixed; rest deferred: sec-api-trust / sec-node-hardening

### `arch-rustlib-4` — Incomplete abstraction: core::github owns gh account/token logic but keeps it private, so callers re-implement it

- **Category**: Architecture coherence
- **Pattern**: Incomplete abstraction: core::github owns gh account/token logic but keeps it private, so callers re-implement it
- **Location**: crates/overlord-core/src/github.rs: gh_token (pub(crate), line 67), gh_read (private, ~440-470); duplicates in crates/overlord/src/merge/gh.rs gh_env (62-76), crates/overlord/src/upgrade/release.rs login_tokens/gh_within (~170-200), crates/overlord/src/plugins/github.rs token (~132)
- **Evidence**: core::github's doc claims 'GitHub as overlord reads it: ... the token of an account', yet `gh auth token -u <account>` is run and trimmed/validated in 4 places (github.rs:68, merge/gh.rs:67, upgrade/release.rs:~180, plugins/github.rs:133) and the 'read `gh auth status --json hosts`, then retry with each working login's token' fallback exists twice (github.rs gh_read line 451 and upgrade/release.rs login_tokens line ~173, which reuses core's logins() but not the retry loop). In total 17 non-test files under crates/overlord/src build `gh` argv themselves.
- **Verification**: `gh auth token -u <account>` is built and validated independently in 4 places: github.rs:67-71 (js_trim), merge/gh.rs:62-76 (js_trim, its own error), upgrade/release.rs:171-190 (adds `-h github.com`, uses first_line) and plugins/github.rs:132-152 (optional account). The copies have already drifted. release.rs's retry loop differs on purpose (keychain fallback, timeout, collected failures), so only token retrieval is truly duplicated. The fix must keep each caller's error mapping and the -h/first_line differences.
- **Impact**: A change in how overlord picks a GitHub identity (e.g. passing `-h github.com`, which release.rs does and the other three do not) must be found and repeated in 4 files and already drifted; bug fixes to the multi-account fallback land in one copy only.
- **Refactor direction**: Make core::github the single owner: expose pub fn account_token(exec, account: Option<&str>) -> Result<String, Error> and a pub fn read_with_any_login(exec, argv, what) built from the existing gh_token/gh_read, then have merge::gh::gh_env, upgrade::release::login_tokens/gh_within and plugins::github::token call them, mapping errors at their own boundary.
- **Severity & priority**: Medium · priority 55 · confidence 0.8
- **Status**: deferred: scoped-github-credential (gh token plumbing)

### `arch-web-1` — Layer inversion: shared lib/ and components/ depend on feature modules

- **Category**: Architecture coherence
- **Pattern**: Layer inversion: shared lib/ and components/ depend on feature modules
- **Location**: web/src/lib/copy.ts:2; web/src/components/panel/actions.ts:5; web/src/components/ImageViewer.tsx:38; web/src/components/Markdown.tsx:23-25
- **Evidence**: lib/copy.ts, components/panel/actions.ts and components/ImageViewer.tsx import postNotice/notifications from @/features/notify/notify; components/Markdown.tsx imports Tokens, useHighlight (features/files/highlight) and FileLink/FileOpener/useFileLinks (features/files/links). features/notify/notify.ts is the app-wide notification store (its own doc: 'The app's one notification store'), imported by 20 files incl. main.tsx, pwa.ts and routes/enroll.tsx.
- **Verification**: Shared layers import feature modules: lib/copy.ts:2, components/panel/actions.ts:5 and components/ImageViewer.tsx:38 import @/features/notify/notify, and components/Markdown.tsx:23-25 imports features/files/highlight and features/files/links. These form real folder-level cycles. features/notify/Details.tsx imports lib/copy, which imports features/notify/notify. features/files/FileBody.tsx imports components/Markdown, which imports features/files/links. notify.ts:1-5 describes itself as 'the app's one notification store'.
- **Impact**: The generic layers cannot be used or tested without pulling in feature folders; the notify feature cannot depend on components/ without creating a cycle, and a change to features/files/links ripples into every Markdown render.
- **Refactor direction**: Move the store half of features/notify/notify.ts (tabStore, notifications, postNotice, postFailure, useNotifications) to lib/notify.ts and leave the UI (Bell, Centre, PopUp) in features/notify; move files/highlight and the link-resolution part of files/links next to Markdown (components/ or lib/) and have features/files import them. Re-point imports; no behaviour change.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `clarity-daemon-1` — Magic strings: due/push kind literals repeated outside the enum that names them

- **Category**: Code clarity
- **Pattern**: Magic strings: due/push kind literals repeated outside the enum that names them
- **Location**: crates/overlord/src/supervisor/tickets.rs:141-170 (DueKind, as_str) and lines 363, 447, 462, 486, 493; crates/overlord/src/supervisor/push.rs:218, 244
- **Evidence**: DueKind::as_str maps Stuck->"stuck", Blocked->"blocked", CiRed->"ci-red-nudge", CiRedEscalate->"ci-red". The same strings are retyped as bare literals in tickets.rs: told(g.pushes, "stuck", ..) (447), told(.., "blocked", ..) (462), told(.., "ci-red", ..) (493), and p.kind == "nudge" (363, 486). push.rs:218 records kind: "nudge" for both NudgeIdle and CiRed, while tell() at push.rs:244 records due.kind.as_str(). The recorded push kind is therefore a second vocabulary that is only linked to DueKind by convention, and the variant names do not match the wire names (CiRedEscalate is serialized as "ci-red", CiRed as "ci-red-nudge").
- **Verification**: There are two vocabularies for push kinds that only stay in step by hand. DueKind::as_str (supervisor/tickets.rs:160-169) owns the strings. told() is then called with retyped literals "stuck" (447), "blocked" (462) and "ci-red" (493), and the nudge filters match p.kind == "nudge" (363, 486). push.rs:218 writes kind "nudge" for both nudging kinds, while tell() at push.rs:244 writes due.kind.as_str(). Renaming a wire name would quietly break the told-once dedup, so the same push would go out again on every pass.
- **Impact**: Renaming a DueKind or adding a nudging kind silently breaks the 'told once' dedup (told() no longer matches), so a mark would be pushed repeatedly. The reader has to cross-reference three files to learn which string means which kind.
- **Refactor direction**: Give pushed kinds named constants (or a PushKind enum with as_str) next to DueKind, use them in told()/the nudge filters/Record.kind, and derive 'told' kind from DueKind (a method such as DueKind::pushed_kind()). Rename CiRedEscalate's wire name or the variant so they agree.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `complex-daemon-2` — Long function, repeated early-return error ladder

- **Category**: Appropriate complexity
- **Pattern**: Long function, repeated early-return error ladder
- **Location**: crates/overlord/src/watcher/run.rs: pub async fn tick (l.80-246)
- **Evidence**: ~167 lines, ~28 decision points; 5 near-identical `match … { Err(err) => { record_failure(...)?; return Ok(()) } }` arms (prompt, model, target, schema, call+parse) and three `store::pause` early returns; reading the session, building lines, calling the model and settling state are in one body.
- **Verification**: crates/overlord/src/watcher/run.rs:170-213 has five identical `Err(err) => { record_failure(&db, key, slug, &err, interval, now)?; return Ok(()); }` arms, for prompt, model, target, schema and call+parse. They sit in a `tick` (80-246) that also reads the session/cursor, filters lines, settles facts and records success. Collapsing the fallible chain into one `Result` and mapping it once is behaviour-preserving.
- **Impact**: Each new step copies the 6-line failure arm; the read/skip/call/record phases cannot be tested separately.
- **Refactor direction**: Move the fallible prompt→model→target→schema→call→parse chain into one `async fn infer(...) -> Result<State, Error>` and map its Err to record_failure once; extract `read_new_lines(...)` for the session-file/cursor phase.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `complex-web-1` — Long function / excessive parameter count (hook)

- **Category**: Appropriate complexity
- **Pattern**: Long function / excessive parameter count (hook)
- **Location**: web/src/features/table/DataTable.tsx:1169-1670 useDataTable
- **Evidence**: One hook of ~501 lines taking a destructured options object with ~30 fields (name,label,rows,columns,rowId,view,onView,groups,defaultFolded,defaultHidden,defaultSort,searchLabel,noun,selectable,bulk,subRows,counted,rowLink,current,rowHint,rowName,rowFlash,rowAttention,empty,tools,secondaryTools,filterInView,remote,motion,phoneTool); ~59 ternaries and ~23 &&/|| inside; 5 state/memo hooks. The file is 2039 lines.
- **Verification**: useDataTable spans web/src/features/table/DataTable.tsx:1169-1664. About 110 of those lines (1200-1309) are the documented options type, so the body is about 355 lines. It already delegates to useStoredList, useColumnVisibility and useStoredSizes but still builds the table, layout, toolbar and body inline, and it has 4 page callers (Inbox, Processes, Roles, Schedules). This is excessive complexity, not a runtime risk, so medium rather than high.
- **Impact**: Hard to test or name; any table feature (folds, sort, filters, selection, remote paging, row decoration) edits this one body.
- **Refactor direction**: Split into hooks per concern (fold/hidden-column persistence, sort/filter state, row model building, selection) and group the row-decoration options (rowLink,rowHint,rowName,rowFlash,rowAttention,current) into one `rowDecor` object; keep useDataTable as the composer.
- **Severity & priority**: Medium · priority 55 · confidence 0.75
- **Status**: fixed

### `design-daemon-1` — Duplicated Logic (DRY)

- **Category**: Design principle adherence
- **Pattern**: Duplicated Logic (DRY)
- **Location**: crates/overlord/src/caller.rs:71 lock; cron/scheduler.rs:40; cron/index.rs:173; jobs/queue.rs:47; mimic/node_keys.rs:21; supervisor/pass.rs:121; supervisor/push.rs:163; supervisor/stagnation.rs:105; upgrade/advise.rs:99; upgrade/run.rs:49; vigie/events.rs:156; vigie/outbox.rs:381; watch429/pass.rs:44; watch429/ticket.rs:221; ci_main/pass.rs:157; footprint/analyse.rs:51 locked; orchestrator/keep.rs:74; reviewer/dispatch.rs:18; reviewer/held.rs:37; reviewer/pool.rs:73; sweeper/pass.rs:38; mesh.rs:166; mesh_bridge.rs:125; titles.rs:219; lavish/runtime.rs:277
- **Evidence**: The same poison-tolerant mutex accessor `x.lock().unwrap_or_else(PoisonError::into_inner)` is re-declared as a private `fn lock`/`fn locked` in 25 daemon-slice files (16 specialised to Mutex<Db>, 4 generic over T, 2 taking a *Deps struct), under two different names.
- **Verification**: grep finds 39 files that each declare their own private poison-tolerant `fn lock`/`fn locked`. Examples: caller.rs:71, cron/scheduler.rs:40, footprint/analyse.rs:51 (`locked`), mesh.rs:166 (generic) and lavish/runtime.rs:277 (Mutex<Live>). The batch counted 25 because it stopped at the daemon slice; the true count across the crate is higher. It is the same one-line policy restated under two names, so it is medium duplication and carries no runtime risk.
- **Impact**: The policy 'a poisoned db mutex is recovered, not propagated' is restated 25 times; changing it (e.g. logging poison, or a lock-timing metric) means editing 25 files, and new modules keep copying it with a third name or signature.
- **Refactor direction**: Add one generic helper (e.g. `pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T>` in overlord-core or a crate-level `sync` module) and replace every local `lock`/`locked` with it; behaviour is identical.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: partly fixed (rest deferred: see list)

### `design-orch-2` — Duplicated logic (DRY): live-slot lookup copied verbatim

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): live-slot lookup copied verbatim
- **Location**: crates/overlord/src/cli/merge.rs live_slot (L96-110) vs crates/overlord/src/merge/slots.rs live_or_refused (L1234-1246)
- **Evidence**: The two bodies match character for character: the same `match slot_of_no(...)` with `Some(s) if s.state.is_open()`, the same refusal texts ("slot {} is {}: no live slot to change" and "no slot #{slot_no} in this workspace"), and the same doc comment. `live_or_refused` is already `pub(crate)` and used by merge/mass_deletion.rs and 5 sites in slots.rs. cli/merge.rs calls its own copy 5 times.
- **Verification**: cli/merge.rs:97-110 `live_slot` has the same body and refusal texts as `pub(crate) live_or_refused` in merge/slots.rs:1234-1246. The finding has two small errors: the CLI copy has 4 call sites (349, 494, 666, 870), not 5, and only the CLI copy carries a doc comment. It is a one-line import swap.
- **Impact**: A change to the live-slot rule or its wording (e.g. treating `called` differently) must be made twice. If it is not, the CLI verbs and the merge module disagree about which slot is live.
- **Refactor direction**: Delete `cli::merge::live_slot` and call `crate::merge::slots::live_or_refused` from the 5 CLI sites.
- **Severity & priority**: Medium · priority 55 · confidence 0.92
- **Status**: deferred: sec-api-trust (cli/merge.rs)

### `design-web-1` — SRP violation / Interface segregation gap

- **Category**: Design principle adherence
- **Pattern**: SRP violation / Interface segregation gap
- **Location**: web/src/features/table/DataTable.tsx :: useDataTable (lines ~1169-1668) and module as a whole
- **Evidence**: Module is 2039 LOC and defines the header cells, column resize handle (ResizeHandle, widthRef/heightRef measurement), filter chips, Search, Toolbar (~390 lines, 753-1145), group rows, body rows, attention/flash tone tables and the useDataTable hook. useDataTable takes ~33 options in one inline object type (name, label, rows, columns, rowId, view, onView, groups, defaultFolded, defaultHidden, defaultSort, searchLabel, noun, selectable, bulk, subRows, counted, rowLink, current, rowHint, rowName, rowFlash, rowAttention, empty, tools, secondaryTools, filterInView, remote{empty,none,facets,total,count,defaults}, motion, phoneTool) and itself owns browser persistence (useStoredList/useStoredSizes under workspace.table.<name>.*), layout measurement, keyboard hotkeys, selection, remote-vs-local filtering, and toolbar/body/selection-bar rendering. Only 4 callers (InboxPage, ProcessesPage, RolesPage, SchedulesPage), each using a subset of options.
- **Verification**: web/src/features/table/DataTable.tsx is 2039 lines and holds the header cells, the resize handle (ResizeHandle at line 352), filter chips (432), Toolbar (753), the useDataTable hook (1169, with about 33 destructured options), GroupRow (1731) and BodyRow (1865). The hook also does browser persistence (useStoredList and useStoredSizes, imported at line 98). That is several concerns in one module and a wide signature. It is maintenance cost, not a runtime risk.
- **Impact**: Any change to toolbar, selection bar, persistence or remote paging lands in the same 2000-line file and the same hook signature; each page must reason about the full option surface; tests must render the whole table to exercise one concern.
- **Refactor direction**: Split by reason to change, keeping the hook's return shape: move Toolbar/Search/FilterChip/FilteredLine to table/Toolbar.tsx, HeaderCell/ResizeHandle/sizing refs to table/Header.tsx, BodyRow/GroupRow/CellContent/tones to table/Body.tsx; inside useDataTable extract useTablePersistence(name, ...) and useTableSelectionBar(...) hooks, and group the row-decoration callbacks (rowLink, rowHint, rowName, rowFlash, rowAttention, counted) into one `rowOptions` object so callers pass only the groups they use.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `arch-orch-2` — Leaky ownership / shotgun surgery: ticket (`subjects`) reads owned by the merge module

- **Category**: Architecture coherence
- **Pattern**: Leaky ownership / shotgun surgery: ticket (`subjects`) reads owned by the merge module
- **Location**: crates/overlord/src/merge/slots.rs ticket_id_of:530, ticket_label:543, slug_of_ticket:548, ticket_session_of:577, subject_pr_of:591; consumers swarm/table.rs:12, guard/facts.rs:17,107, cli/review.rs:12,33,132, cli/merge.rs:64-78,263,403-405, merge/attach.rs:293
- **Evidence**: `store/tickets.rs` owns the subjects table (record_of, get, list, assign, close), yet `merge/slots.rs` runs its own SQL on `subjects` for id, slug, old_id and session lookups. Swarm, guard and cli import these ticket reads from merge::slots. Other ad-hoc `SELECT ... FROM subjects` queries outside store/tickets.rs: merge/push_grants.rs:400, swarm/fresh.rs:21, swarm/start.rs:74, sweeper/broadcast.rs:36, store/sessions.rs:846. `slug_of_ticket` (new id, then old_id, with did-you-mean) duplicates the old-id fallback in swarm/which_id.rs `which_id`/`db_hits`. cli/merge.rs:66 and :403 hand-write `ticket_id_of(..).unwrap_or_else(|| slug.to_owned())`, which is `ticket_label`.
- **Verification**: slots.rs:530-592 runs its own SELECTs on `subjects` for id, slug/old_id and session, while store/tickets.rs owns that table (record_of, the SELECTs at :179/:236). cli/merge.rs:66 and :403 hand-write `ticket_id_of(..).unwrap_or_else(|| slug.to_owned())`, which is exactly ticket_label (slots.rs:543), and swarm/which_id.rs:83 re-implements the old_id fallback. Raw subjects SQL also appears in swarm/fresh.rs:21, merge/push_grants.rs:400 and store/sessions.rs:846. guard/facts.rs:17,107 imports ticket_session_of (deferred: sec-guard-gaps), so the fix must keep a re-export in merge::slots for that importer.
- **Impact**: A change to how tickets are identified or assigned (id scheme, old_id retirement, session column) needs edits in 8+ files across 6 modules. The dependency direction is inverted: swarm, guard and cli depend on `merge` to read a ticket, a lower-level fact. The id-resolution and old-id fallback rules are implemented twice and can diverge.
- **Refactor direction**: Move ticket_id_of, ticket_label, slug_of_ticket and ticket_session_of into store/tickets.rs, beside record_of. Have slug_of_ticket and which_id share one old-id fallback. Replace the raw `subjects` SELECTs in swarm/fresh.rs, swarm/start.rs and merge/push_grants.rs with store::tickets calls. Use ticket_label in cli/merge.rs.
- **Severity & priority**: Medium · priority 52 · confidence 0.75
- **Status**: partly fixed: lookups in store/tickets.rs (`ticket_*`), store/sessions.rs and swarm/fresh.rs go through them, old-id fallback shared; cli/merge.rs, merge/push_grants.rs (deferred: sec-api-trust) and swarm/start.rs (deferred: sec-session-isolation) keep their SQL/aliases; sweeper/broadcast.rs declined: routing it changes behaviour (see Needs a human)

### `arch-daemon-4` — Generic job-queue infrastructure contains feature logic and depends on its consumers (jobs↔cron, jobs↔hindsight)

- **Category**: Architecture coherence
- **Pattern**: Generic job-queue infrastructure contains feature logic and depends on its consumers (jobs↔cron, jobs↔hindsight)
- **Location**: crates/overlord/src/jobs/queue.rs:31-33 (imports cron::run, swarm::hooks::Hooks, telemetry::otel), :80-105 (queue_retain), :284-310 (run → cron::run::record_result); crates/overlord/src/jobs/handlers.rs:7-23
- **Evidence**: jobs/queue.rs is the queue (enqueue/claim/bury), yet it hosts `queue_retain`, a hindsight-specific enqueue of 'hindsight.retain' gated by swarm::hooks::Hooks::hooks_enabled with a 'hindsight: skipped …' log. It also calls cron::run::record_result/result_text after every job. Meanwhile cron/scheduler.rs reads the jobs table and cron imports jobs 3× (cron→jobs, jobs→cron cycle). jobs/handlers.rs imports six domains' handler tables (backup, hindsight, lavish, memory, sweeper, upgrade), and daemon/compose.rs registers the rest, so job registration is split between two places plus the JOB_ACTIONS list in jobs/actions.rs.
- **Verification**: jobs/queue.rs:31-32 imports cron::run and swarm::hooks::Hooks. queue_retain (:82-105) is hindsight-specific: it enqueues 'hindsight.retain' and logs a 'hindsight: skipped' message. Its only caller is memory/hooks.rs:19,158, not hindsight as the finding says. run() calls cron::run::record_result at :284 and :303, while cron imports jobs back (cron/scheduler.rs:20, index.rs:19, run.rs:17), so jobs↔cron is a cycle. Handler tables are registered in two places: jobs/handlers.rs and daemon/compose.rs.
- **Impact**: The queue cannot change or be tested without cron, swarm hooks and hindsight's rules. Adding a job type touches the domain module, jobs/actions.rs, and either jobs/handlers.rs or daemon/compose.rs, depending on whether it needs the runtime.
- **Refactor direction**: Move queue_retain into hindsight (it only needs jobs::queue::enqueue). Have run() return the outcome and let the consumer loop (or a hook the cron module registers) call cron::run::record_result. Register all handler tables in one place, the composition root (daemon/compose.rs), so jobs/ has no domain imports.
- **Severity & priority**: Medium · priority 50 · confidence 0.8
- **Status**: partly fixed

### `arch-web-2` — Shared page chrome owned by a feature, creating feature-level dependency cycles

- **Category**: Architecture coherence
- **Pattern**: Shared page chrome owned by a feature, creating feature-level dependency cycles
- **Location**: web/src/features/shell/PageHeader.tsx; web/src/features/shell/strip.ts
- **Evidence**: PageHeader/HEADER_BAR/PAGE_MARGIN and STRIP_CELL/SHEET_ROW are imported by 17 files across agentCounts, chat, dock, inbox, memory, processes, roles, schedules, sessions, settings, setup, usage and routes/_authed/index.tsx. Meanwhile shell imports those features: Shell.tsx:20-21 (processes/ProcessCount, usage/Usage), StatusStrip.tsx:2-4, Footer.tsx:44 (chat/drafts). Result: shell<->processes (ProcessCount.tsx:7 imports shell/strip), shell<->usage (Usage.tsx:53), shell<->chat (SessionChat.tsx:18, Navigator.tsx:24). PageHeader itself imports dock/DockToggle and notify/Bell.
- **Verification**: PageHeader and strip are imported by 17+ non-shell files, including SessionChat.tsx:18, ProcessCount.tsx:7 and Usage.tsx:53. In the other direction, shell imports those features in Shell.tsx:15-21, StatusStrip.tsx:1-4 and Footer.tsx:44. PageHeader.tsx:6-7 itself imports dock/DockToggle and notify/Bell. This makes shell↔processes, shell↔usage and shell↔chat bidirectional. The move is a pure import re-point if the DockToggle/Bell slots are passed in as props.
- **Impact**: The shell feature is both the top-level frame and a primitive library, so feature boundaries are bidirectional; a change to the header styling or the shell's composition touches files on both sides and the feature graph cannot be layered.
- **Refactor direction**: Move PageHeader.tsx and strip.ts to components/page/ (or components/panel/), passing the DockToggle/NotifyBell slots as children or props from Shell, so features depend on components/ and only shell depends on features.
- **Severity & priority**: Medium · priority 50 · confidence 0.85
- **Status**: fixed

### `complex-daemon-4` — Parameter count (suppressed lint)

- **Category**: Appropriate complexity
- **Pattern**: Parameter count (suppressed lint)
- **Location**: crates/overlord/src/reviewer/held.rs: work_on_held (l.182-, 9 params); watch_held (l.42-176)
- **Evidence**: work_on_held takes db,key,now,notify,memory,window,&request,sighted,&mut out under allow(too_many_arguments). watch_held is ~135 lines, ~28 decision points, nesting 5 deep (for → if → match → match → Some(nudged) arm) mixing DB reads, pane status, idle/working clocks, nudging and take-back.
- **Verification**: reviewer/held.rs:42-176 `watch_held` interleaves DB loading, pane status, idle/working clock resets, nudging and take-back, nesting about 5 deep. `work_on_held` (182+) has 9 params under `allow(too_many_arguments)` and a `&mut Vec<String>` out-param. It also duplicates the nudge (`Notice`/`tell`/`mark_nudged`/out push) and take-back/untold logic from the idle path at 124-165, which strengthens the case.
- **Impact**: Hard to reason about which clock (idle_since vs working_since) is reset on which path; the 'out' accumulator is a mutable out-parameter.
- **Refactor direction**: Split watch_held into load_held(), per-request `judge(request, pane_state) -> Action` (Nudge/TakeBack/None) and an apply step; bundle key/now/notify/memory into a `HeldPass` struct and return Vec<String> instead of &mut out.
- **Severity & priority**: Medium · priority 50 · confidence 0.8
- **Status**: fixed

### `complex-orch-11` — Long function / nesting

- **Category**: Appropriate complexity
- **Pattern**: Long function / nesting
- **Location**: crates/overlord/src/merge/slots.rs: fn plan (line 2223-2386)
- **Evidence**: ~163 lines, CC ~44, depth ~6 in the merge planning ordering.
- **Verification**: `plan` (crates/overlord/src/merge/slots.rs:2223-2386) really is about 163 lines. It does four jobs in one body: out-of-order filtering (auto-merge, train, dependency loop), a multi-key queue sort, blocker detection, and a nested match on (state, blocker) that builds the waiting text, with review-held/waiting sub-matches at ~2315-2335. Cyclomatic complexity is well above 15. Each phase can be pulled out as a named function without changing behaviour.
- **Impact**: Core ordering algorithm in a single function; hard to verify rules independently.
- **Refactor direction**: Split into phases (collect, order, assign wait reasons) as named fns.
- **Severity & priority**: Medium · priority 50 · confidence 0.85
- **Status**: fixed

### `complex-web-2` — Long function / excessive parameter count (component)

- **Category**: Appropriate complexity
- **Pattern**: Long function / excessive parameter count (component)
- **Location**: web/src/features/table/DataTable.tsx:753-1145 Toolbar
- **Evidence**: ~392-line component with 22 destructured props (table,view,onView,groups,searchLabel,hideable,empty,shown,total,noun,served,settle,countText,children,widths,sortable,defaultSort,secondary,selectAll,filterInView,primary,phoneTool); ~44 ternaries and ~29 &&/|| in the body; contains a nested onControl handler at ~1145.
- **Verification**: Toolbar at DataTable.tsx:753-1142 takes 22 destructured props (754-775) and has one caller (DataTable.tsx:1456), so the props are a data clump passed down from useDataTable. Search is already extracted (633), but the filter, View and sort menus remain inline. It is a long component rather than a failure risk, so medium.
- **Impact**: Props travel unchanged from useDataTable options (data clump); changing the toolbar means touching a 392-line body that mixes search, filter chips, View menu, sort menu, phone overflow.
- **Refactor direction**: Extract SearchSection, FilterChips, ViewMenu and SortMenu components, each taking only the props it uses; pass grouped objects (counts:{shown,total,noun,countText}, sort:{sortable,defaultSort}).
- **Severity & priority**: Medium · priority 50 · confidence 0.75
- **Status**: fixed

### `design-daemon-2` — Duplicated Logic (DRY) with divergent semantics

- **Category**: Design principle adherence
- **Pattern**: Duplicated Logic (DRY) with divergent semantics
- **Location**: crates/overlord/src/tool_pins.rs:280-302 (numbers, at_least) and crates/overlord/src/doctor/host.rs:261-280 (parts, at_least)
- **Evidence**: Two private-to-module `at_least` version comparators answer the same question for the same pins: tool_pins strips a leading `v`, parses parts as u64 with non-numbers → 0, and compares max(len) parts; doctor::host parses parts as f64 with non-numbers → NaN (never equal, so `a > b` false), does not strip `v`, and compares only `min`'s parts. doctor::host::at_least is also used by omp.rs:184 and lavish/tools.rs:68.
- **Verification**: tool_pins.rs:281-302 parses each part as u64 (failures become 0), strips a leading `v` and compares up to the longer version. doctor/host.rs:262-280 parses parts as f64 with NaN on failure, does not strip `v` and compares only the minimum's parts. The host version is used by omp.rs:184, lavish/tools.rs:14/68 and host.rs:346. Host's mirroring of TS `Number` is deliberate per its comment, but the two comparators diverge on the same pins. Unifying them changes edge-case behaviour, so the chosen semantics must be pinned in tests.
- **Impact**: The same installed version can be judged differently by `Pin::accepts` (tool_pins) and by `doctor --host` / omp readiness (host::at_least), e.g. `v1.13.0` vs floor `1.12.0` passes one and fails the other; a fix to one comparator silently misses the other.
- **Refactor direction**: Keep one comparator (e.g. in tool_pins or overlord-core::version) with explicitly chosen semantics, make doctor::host, omp.rs and lavish/tools.rs call it, and pin the edge cases (leading v, non-numeric part, differing lengths) in its tests.
- **Severity & priority**: Medium · priority 50 · confidence 0.75
- **Status**: partly fixed (shared loop; semantics kept apart, pinned)

### `design-orch-4` — SRP violation: merge/slots.rs mixes persistence, review workflow, ticket/session lookups, planning, rendering and notifications

- **Category**: Design principle adherence
- **Pattern**: SRP violation: merge/slots.rs mixes persistence, review workflow, ticket/session lookups, planning, rendering and notifications
- **Location**: crates/overlord/src/merge/slots.rs (2886 lines): slot rows L232-460; ticket/session lookups L530-645; verdicts and review requests L646-1125; slot state machine L1140-2016; settlement L2018-2186; plan L2188-2436; JSON and text rendering slot_json/slot_line L2495-2628; async notices tell_orchestrator..tell_holder L2637-2886
- **Evidence**: One module holds: SQL row mapping (`slot_row`, `slots_where`), ticket and session queries (`slug_of_ticket`, `ticket_session_of`, `orchestrator_name`, `require_orchestrator`), review verdict storage and reviewer reassignment (`record_verdict`, `reassign_reviewer`, `ask_review`), the order/attach/refresh/call/revoke/waive/extend state machine, the queue planner (`plan`, ~165 lines), presentation (`slot_json`, `slot_line`, `minutes`), and async I/O that messages sessions (`tell_orchestrator_on`, `tell_slots_moved`, `tell_moved_holders`, `tell_trains_ended_by_rename`, `tell_worker`, `tell_holder`). The last group takes `&Mutex<Db>` and has its own `lock` helper.
- **Verification**: merge/slots.rs is 2886 lines. It holds row mapping (slot_row:240, slots_where:286), ticket/session lookups (slug_of_ticket:548 to require_orchestrator:628), verdicts and review requests (record_verdict:724 to ask_review_of_pr:1116), the planner (plan:2223), rendering (slot_json:2495, slot_line:2570) and async notices with their own lock (2630-2886). Splitting it along these existing section boundaries is behaviour-preserving but touches many import sites.
- **Impact**: Six unrelated reasons to change share one file and one import set (notice, reviewer::requests, vocab, profile, store::sessions). A wording change to the board, a planner rule or a new notice all edit the same 2.9k-line file. Pure state-machine code cannot be read or tested apart from the async messaging that also lives there.
- **Refactor direction**: Split along the existing section boundaries into sibling modules: slots (rows + state machine), reviews (verdicts, review state/label, ask_review), plan, render (slot_json/slot_line), notices (tell_*), and move the ticket/session lookups to store::tickets / store::sessions. Keep `slots` re-exporting nothing; update the imports of the callers.
- **Severity & priority**: Medium · priority 50 · confidence 0.8
- **Status**: fixed

### `arch-rustlib-1` — Leaky abstraction / layering: shipped migration steps depend on live library code

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction / layering: shipped migration steps depend on live library code
- **Location**: crates/overlord-db/src/migrations.rs: cut_state/cut_call_markup (lines ~2625-2660), step 9 backfill (~3125-3145), write_layer & prompt-layer conversion (~4200-4330, ~4518); crates/overlord-db/src/history.rs (TABLE, insert, used by step 54)
- **Evidence**: migrations.rs header (lines 5-6) states 'Append only. A shipped step never changes', and line 2242 freezes PIN_TITLE_MAX because overlord::pins::TITLE_MAX is something 'a step may not import'. Yet shipped steps call live overlord-core code: overlord_core::call_markup::{cut, MARKERS} (2637, 2649), overlord_core::citation::provenance (3139), overlord_core::prompt_layer::{Layer, RuleWhen, Place, BlockLayer, RuleLayer, Origin, delta} and overlord_core::prompt_doc::{PromptDoc, Rule} (4216-4519); step 54 fills ticket_history through overlord_db::history, which builds entries with overlord_core::ticket_history::{note_entry, summary_entry, merge_event_entry, ...}. The repo's own freeze rule is applied to a constant but not to these functions/types.
- **Verification**: migrations.rs:5-6 says a shipped step never changes, yet step 39 (cut_state/cut_call_markup, 2630-2650) calls overlord_core::call_markup::{cut,MARKERS}, step 9 calls overlord_core::citation::provenance (3139), the prompt-layer steps use prompt_layer/prompt_doc types (4216-4519), and step 54 is crate::history::create_and_backfill (553), which imports overlord_core::ticket_history (history.rs:5). An edit to that live code changes what an unrun shipped step writes. The PIN_TITLE_MAX comment (2242) is about a crate it cannot import, not an explicit freeze rule, so the claimed self-inconsistency is overstated. The coupling risk is real.
- **Impact**: Any later edit to call_markup, citation, prompt_layer, prompt_doc or ticket_history silently changes what an already-shipped step writes on a db that has not run it yet (an install upgraded from an older version, or a fresh db replaying all steps), so two dbs at the same user_version can hold different data; a type change in prompt_layer can also break compilation of a step that must never change.
- **Refactor direction**: Apply the existing PIN_TITLE_MAX rule to code: copy the exact behaviour each shipped step needs into private, step-local functions/types inside migrations.rs (or a migrations/frozen/ submodule), e.g. a frozen cut_call_markup, provenance and prompt-layer row writer, and make history.rs's step-54 backfill use a frozen copy of the entry builders; live code keeps evolving without touching shipped steps.
- **Severity & priority**: Medium · priority 48 · confidence 0.75
- **Status**: deferred: sec-api-trust (overlord-db migrations.rs)

### `arch-web-4` — God module: DataTable.tsx owns every table concern

- **Category**: Architecture coherence
- **Pattern**: God module: DataTable.tsx owns every table concern
- **Location**: web/src/features/table/DataTable.tsx (2039 LOC): Toolbar 753-1145, useDataTable 1169-1670, BodyRow 1865-2029
- **Evidence**: One file holds facets/filter menus (108-160), sortable header cells (201-290), column resize handles (290-430), filter chips and filtered line (432-546), search box (633-752), the 390-line Toolbar, the 500-line useDataTable hook, empty state, group rows, primary control, attention/flash tone tables (1841-1864) and row/cell rendering; 30 imports. Imported by 6 features and 5 routes.
- **Verification**: DataTable.tsx runs to about 2040 lines. It holds facets/FilterItems (116-160), HeaderCell (201), ResizeHandle (352), FilterChip/FilteredLine (432-546), the toolbar, useDataTable, row rendering and drawCell/CellContent (2030-2040). It is imported by InboxPage, ProcessesPage, RolesPage, SchedulesPage, SessionsPage and a story. Splitting along the existing function seams is behaviour-preserving. The cost is maintenance and merge friction, not a runtime risk, so it stays medium.
- **Impact**: Every change to any table aspect (resize, search, grouping, row tones) edits the same 2k-line file used by all list pages, raising merge conflicts and making the 957-line dataTable.test.tsx the only spec for unrelated behaviours.
- **Refactor direction**: Split along the existing function seams into features/table/{header.tsx (HeaderCell, SortMark, ResizeHandle), filters.tsx (FilterItems, FilterChip, FilteredLine, facets), toolbar.tsx (Search, Toolbar), rows.tsx (GroupRow, BodyRow, CellContent, ATTENTION/FLASH), useDataTable.ts}; DataTable.tsx re-exports nothing new, callers import from the file that owns the symbol.
- **Severity & priority**: Medium · priority 45 · confidence 0.8
- **Status**: fixed

### `clarity-daemon-3` — Time units and types carried in untyped f64/i64 with inconsistent field names

- **Category**: Code clarity
- **Pattern**: Time units and types carried in untyped f64/i64 with inconsistent field names
- **Location**: crates/overlord/src/supervisor/stagnation.rs:238-241, 254-266, 525, 541; processes/files.rs:300-309 (Sample), 110 (mtime_ms); processes/pass.rs:37 (now_ms); processes/loop_.rs:171; processes/runner.rs:505; mimic/state.rs:112-117; config/row.rs:574; secrets/store.rs:97-99; vigie/merge.rs:146-149
- **Evidence**: Epoch seconds and epoch milliseconds are both plain f64. processes::Sample is documented as 'epoch seconds' with `at`/`busy_at` and `cpu_ms`, while request/admit/output `.at` values from the process files are milliseconds: stagnation.rs:525 `.map_or(listed.request.at, |a| a.at) / 1000.0` and :541 `o.at / 1000.0` convert them by hand; runner.rs:505 divides `(deps.now)() - since` by 1000.0; loop_.rs:171 multiplies clock.now() by 1000.0. The suffix `_ts` is f64 in supervisor/store (46 Option<f64> fields), i64 in config/row.rs:574, prompts/store.rs:52, secrets/store.rs:97-99, and a String in vigie/merge.rs:146/149 (scan_start_ts, scan_end_ts). `at` means ms in one struct and seconds in another; mimic read() takes `checked_at_ms` and stores it as `checked_at`.
- **Verification**: In processes/files.rs, Output.at is epoch ms (doc at 283, field at 287) while Sample.at is epoch seconds (doc at 302, field at 307). Both are plain f64 fields named `at` in the same file. stagnation.rs:525 and :541 convert with a hand-written `/ 1000.0`, and next_sample multiplies by 1000.0 inside its comparison. A missed conversion compiles and is off by 1000x. The fix is behaviour-preserving if it uses unit-suffixed names or newtypes with serde renames, so the on-disk JSON and the Vigie wire fields (vigie/merge.rs:146,149 scan_*_ts, an external contract) keep their names.
- **Impact**: A call site cannot tell from a field named `at` or `ts` whether it holds seconds or ms, nor its type; a missed /1000.0 yields a value off by 1000x that still compiles. Conversions are scattered.
- **Refactor direction**: Suffix every f64 time field with its unit (`_s` / `_ms`) or wrap in a newtype (EpochSeconds / EpochMillis); convert once where process files are read (processes/files.rs) so stagnation.rs receives seconds; keep `_ts` for one type and rename the String timestamps (`_iso`).
- **Severity & priority**: Medium · priority 45 · confidence 0.8
- **Status**: fixed except fields whose constructors are off-limits

### `complex-daemon-1` — Long function / mixed abstraction levels

- **Category**: Appropriate complexity
- **Pattern**: Long function / mixed abstraction levels
- **Location**: crates/overlord/src/daemon/mod.rs: async fn serve (l.503-705)
- **Evidence**: ~203 lines, ~21 decision points, 6 parameters; one body does bind cleanup, skill-source migration, hooks, event bus, hosting load, runtime build, cron scheduler, mimic spawn, mesh relaying, listener/router, shutdown ordering inside a nested `async {}` block plus several tokio::spawn blocks.
- **Verification**: crates/overlord/src/daemon/mod.rs:503-705: `serve` runs to about 200 lines. In one body it does bind cleanup, the skill-source migration, hooks, the event bus, `Hosting::load`, an inner `async {}` block that builds the runtime and the cron scheduler, several `tokio::spawn`s (mimic, mesh relay, voice, omp readiness loop), router/listener setup and the ordered shutdown. Ordering lives in comments, but it is a linear boot orchestrator with no crash risk, so medium holds.
- **Impact**: The daemon boot sequence cannot be tested in parts; startup-order constraints live only in comments, so reordering a step is risky.
- **Refactor direction**: Extract named boot phases (prepare_state, start_background_tasks, run_until_stop, shutdown) taking a small struct of the shared handles; keep the order in one short orchestrating function. Group env/clock/startup/open_db into a `ServeDeps` struct.
- **Severity & priority**: Medium · priority 45 · confidence 0.6
- **Status**: deferred: sec-session-isolation (daemon/mod.rs serve)

### `complex-daemon-5` — High cyclomatic complexity, many sequential stages

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity, many sequential stages
- **Location**: crates/overlord/src/memory/recall.rs: pub async fn search (l.91-220)
- **Evidence**: ~130 lines, ~33 decision points, nesting up to 7 levels in the vector stage (match embedder → if stored.is_empty → match timeout → match vectors.first → closure chains); lexical, vector, fusion, rerank stages inline.
- **Verification**: memory/recall.rs:91-220 `search` runs the lexical, vector, RRF fusion and rerank stages inline. The vector stage nests match embedder → if stored.is_empty → match timeout → match vectors.first, about 6 levels, and the rerank stage is similar. Each stage is self-contained and returns a `Stage`, so extracting `vector_stage`/`fuse_hits`/`rerank_stage` is straightforward and behaviour-preserving.
- **Impact**: The vector and rerank stages can only be exercised through the whole search; the deepest arms are arrow-shaped.
- **Refactor direction**: Extract `async fn vector_stage(db, req, left) -> (Stage, Vec<(i64,f32)>)`, `fn fuse_hits(...) -> Vec<Hit>` and `async fn rerank_stage(hits, req, left) -> Stage`; use early returns.
- **Severity & priority**: Medium · priority 45 · confidence 0.8
- **Status**: fixed

### `complex-web-14` — Long functions in one file

- **Category**: Appropriate complexity
- **Pattern**: Long functions in one file
- **Location**: web/src/features/table/DataTable.tsx:1865-2029 BodyRow, 201-315 HeaderCell, 633-753 Search
- **Evidence**: BodyRow ~164 lines, HeaderCell ~114, Search ~120, ResizeHandle ~80, in a single 2039-line file with 25+ top-level functions.
- **Verification**: DataTable.tsx is about 2040 lines with 25 top-level functions. The cited ranges match: BodyRow 1865-2029, HeaderCell 201-315, ResizeHandle 352-432, Search 633-753. The worse offenders are uncited: Toolbar spans 753-1145 (~390 lines) and useDataTable 1169-1670 (~500 lines). Splitting the file into toolbar, header, body and hook modules is a behaviour-preserving move.
- **Impact**: The file is the single point for every table concern; finding anything requires scanning 2000 lines.
- **Refactor direction**: Split into table/ modules: Toolbar.tsx, Header.tsx (HeaderCell, ResizeHandle, FilterChip), Body.tsx (BodyRow, GroupRow), useDataTable.ts.
- **Severity & priority**: Medium · priority 45 · confidence 0.75
- **Status**: fixed

### `dead-rustlib-1` — Unreferenced export duplicated by hand-written copies

- **Category**: Dead code
- **Pattern**: Unreferenced export duplicated by hand-written copies
- **Location**: crates/overlord-core/src/errors.rs: one_of (lines 126-143); hand-written copies in crates/overlord/src/cron/index.rs:78-84 and crates/overlord/src/jobs/queue.rs:66-73
- **Evidence**: Its doc comment says one_of is "the refusal every caller was writing by hand: `<field> <value>: one of a, b, c`", but `rg -w one_of crates` finds only the definition and its own inline #[cfg(test)] tests (errors.rs:146-158). No crate calls it. The same refusal is still written by hand in cron/index.rs:79-83 ("unknown action {}: one of {}") and jobs/queue.rs:66-72 ("unknown job type {}: one of {}", with its own sort of JOB_ACTIONS).
- **Verification**: overlord-core/src/errors.rs:128 `one_of` has no caller outside its own inline tests (errors.rs:146-157). Two hand-written versions of the same refusal remain in cron/index.rs:78-84 ("unknown action {}: one of {}") and jobs/queue.rs:64-72 ("unknown job type {}: one of {}"), and both quote the value with repr() rather than JSON. This is duplication in two places next to an unused helper.
- **Impact**: The shared helper and the two hand-written copies can drift apart: one_of quotes with JSON.stringify, while the copies use repr(). Readers can't tell which form is the convention, and the helper's tests cover behaviour nothing in production runs.
- **Refactor direction**: Either route cron/index.rs and jobs/queue.rs through overlord_core::errors::one_of (passing shown = Some(&repr(..)) so their messages stay byte-identical), or delete one_of and its tests. Don't keep both.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed (one_of used, messages byte-identical)

### `dead-web-1` — Orphan files (only a story imports them)

- **Category**: Dead code
- **Pattern**: Orphan files (only a story imports them)
- **Location**: web/src/components/ui/item.tsx (188 lines), message-scroller.tsx (127), field.tsx (224), table.tsx (106), breadcrumb.tsx (100), message.tsx (84), button-group.tsx (78), scroll-area.tsx (49), radio-group.tsx (35)
- **Evidence**: Import-graph resolution over web/, packages/, plugin-sdk/ (relative, @/ and dynamic imports): each file's sole importer is its own *.stories.tsx (e.g. item.stories.tsx:13, message-scroller.stories.tsx:10, field.stories.tsx:14, table.stories.tsx:12). No production file imports any of them; ReadingSection.tsx uses @base-ui/react/radio-group directly instead of ui/radio-group. 911 lines in total, plus their stories.
- **Verification**: A grep for imports of all nine `components/ui/*` modules (both `@/` and relative paths) across web/, packages/ and plugin-sdk/ finds only their own *.stories.tsx files (e.g. item.stories.tsx:13, table.stories.tsx:12, radio-group.stories.tsx:4). No production importer exists, and neither DESIGN.md nor AGENTS.md says to keep unused shadcn primitives. They can be re-added from the registry later (web/components.json is the shadcn schema).
- **Impact**: About 900 lines of vendored primitives (and nine stories) are maintained, linted and type-checked with no consumer; they suggest components the app uses when it does not.
- **Refactor direction**: Delete the nine files and their stories; re-add from the shadcn registry (components.json) when a feature needs one.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed

### `design-orch-3` — Duplicated logic (DRY): parallel admin-merge and protected-push grant modules plus their CLI verbs

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): parallel admin-merge and protected-push grant modules plus their CLI verbs
- **Location**: crates/overlord/src/merge/push_grants.rs (L29-450) vs crates/overlord/src/merge/admin_grants.rs (L31-488); crates/overlord/src/cli/merge.rs admin_ask/admin_request/admin_revoke/admin_status (L1556-1665) vs push_ask/push_request/push_revoke/push_status (L1667-1783)
- **Evidence**: The two grant modules declare the same function set in the same order: `covers`, `level`, `window_minutes`, `named_repo`, `read_grants`, `grant_for`, `allowed`, `grants`, `grant`, `request`, `revoke`, `record_*`, `event`, a `Line` enum and `ticket_line`. A diff of `PushGrant`..`grants` (≈150 lines) differs only in the type name, the ladder constant (`PROTECTED_PUSH_LADDER` vs `ADMIN_MERGE_LADDER`), branch vs pr, and comment wording. `named_repo` is identical apart from one doc comment. Each module has its own `ticket_line` with the same subjects query and the same history::append shape. The 4 CLI handler pairs repeat the same Keyed/Gate/require_*/grant/notice/JSON sequence.
- **Verification**: push_grants.rs:29-160 and admin_grants.rs:31-165 have parallel structs and parallel level/window_minutes/read_grants/grant_for/allowed/grants functions, and `named_repo` is identical (push_grants.rs:64, admin_grants.rs:69). The finding overstates it in two places. `covers` differs in substance: admin has a pr==0 repo-wide rule that ask-every-time excludes. `ticket_line` does not share a query: push looks up subjects by session (push_grants.rs:398), admin calls slug_of_pr (admin_grants.rs:432). The shared yes_holds/Ladder already lives in ladder.rs. A full generic store risks the wrong abstraction; extracting named_repo and the read/filter skeleton is safe.
- **Impact**: Every rule of the yes ladder (expiry, level tightening, revoke semantics, ticket line format) is written twice in the domain and twice in the CLI. A security-relevant fix to one, such as the expiry or level check in `covers`/`allowed`, can silently miss the other.
- **Refactor direction**: Extract a generic grant store keyed by a small `GrantScope` (a branch, or a PR number with a repo-wide 0) over the shared `Ladder` in merge/ladder.rs. It would provide read/grant/request/revoke/allowed and ticket_line once, with the two modules supplying only the scope check, the event names and the message wording. Factor the CLI handlers the same way, with one parameterised ask/request/revoke/status set.
- **Severity & priority**: Medium · priority 45 · confidence 0.6
- **Status**: deferred: sec-api-trust (merge admin/push grants)

### `design-rustlib-2` — SRP violation: module mixing unrelated concerns

- **Category**: Design principle adherence
- **Pattern**: SRP violation: module mixing unrelated concerns
- **Location**: crates/overlord-core/src/state.rs (whole module: StateDir L109-193, time helpers timestamp/hhmm/iso/iso_millis/parse_ts/date_utc/days_from_civil L197-344, LogSink thread-local L224-239, api_port L346, open_lock_file L355)
- **Evidence**: A module named `state` (described as the state dir) holds five concerns with no shared data: (1) state-dir path resolution and secret file names, (2) roughly 150 lines of time parsing and formatting, including a hand-written Hinnant civil-date algorithm and Paris-timezone wall clock, (3) a thread-local log sink consumed by overlord::telemetry, (4) the API port read from env, (5) flock lock-file opening. Callers import `state::iso` in 38 files, `iso_millis` in 7, `parse_ts` in 6, `hhmm` in 5, `open_lock_file` in 5 and `set_log_sink`/`log_sink` in 2, mostly for time formatting that has nothing to do with the state dir.
- **Verification**: overlord-core/src/state.rs mixes concerns. Lines 36-193 hold state-dir logic, 197-344 time parsing and formatting (timestamp, hhmm, iso, iso_millis, parse_ts, days_from_civil), 226-239 the thread-local log sink, 346 api_port and 355 open_lock_file. These pieces share no data. Moving them into separate modules is a mechanical import change that keeps behaviour.
- **Impact**: Finding a time-format function means knowing it lives in `state`. Changes to time semantics, logging redirection or state-dir layout all touch the same file and its test module. The module name says nothing about most of what it holds.
- **Refactor direction**: Move timestamp/hhmm/iso/iso_millis/parse_ts and their helpers into a `time` module (next to clock.rs), LogSink into a `log_sink` module, and open_lock_file into a `lock_file` module. Keep StateDir, the file-name consts, refuse_live and live_state_dir in `state`. Update the imports at call sites; behavior is unchanged.
- **Severity & priority**: Medium · priority 45 · confidence 0.75
- **Status**: deferred: sec-guard-gaps + sec-session-isolation (overlord-core state.rs)

### `state-web-1` — Hand-rolled external-store subscription (RC-09) duplicating an existing useSyncExternalStore hook

- **Category**: State management
- **Pattern**: Hand-rolled external-store subscription (RC-09) duplicating an existing useSyncExternalStore hook
- **Location**: web/src/components/ui/use-mobile.ts::useIsMobile (lines 11-25); web/src/lib/media.ts::useMediaQuery (lines 4-18)
- **Evidence**: useIsMobile keeps matchMedia's answer in useState and syncs it from a useEffect that adds a 'change' listener and calls onChange() once after mount; lib/media.ts already exposes useMediaQuery built on useSyncExternalStore for the same matchMedia source. useIsMobile is imported by 15+ components (dropdown-menu, select, sidebar, Composer, SessionChat, DockProvider, NeedsBand, BulkTodoActions, TodoPanel, inbox/columns, TicketHistory, settings/Row, SettingsPage...), while table/state.ts::useBand derives a third viewport answer from window 'resize'.
- **Verification**: use-mobile.ts:11-25 re-implements matchMedia subscription with useState+useEffect (including a redundant onChange() after mount) while lib/media.ts:4-18 already offers useMediaQuery on useSyncExternalStore; useIsMobile has ~20 call sites (dropdown-menu, select, sidebar, Composer, DataTable x2, Shell…). The 'stale one commit' claim is weak since the useState initializer reads the live value, but the duplicated store logic is real.
- **Impact**: Each of the 15+ consumers carries a mirrored copy of the viewport state that can be stale for one commit after mount or a breakpoint crossing (extra render, possible tearing in concurrent renders); three different viewport sources (matchMedia 768px, useMediaQuery, resize band) can disagree at a breakpoint.
- **Refactor direction**: Reimplement useIsMobile as `useMediaQuery("(max-width: 767px)")` (keeping its name and the innerWidth fallback in the snapshot), so every caller reads one useSyncExternalStore snapshot; consider deriving useBand from the same media-query store.
- **Severity & priority**: Medium · priority 45 · confidence 0.7
- **Status**: fixed

### `arch-daemon-3` — Inconsistent ownership of settings: two conventions, and config depends on ~20 feature modules

- **Category**: Architecture coherence
- **Pattern**: Inconsistent ownership of settings: two conventions, and config depends on ~20 feature modules
- **Location**: crates/overlord/src/config/stored.rs:110-135 (WATCHERS_*, SWEEPER_*, TITLES_*, FOOTPRINT_MODEL, MEMORY_BACKEND), crates/overlord/src/config/settings.rs:150-175,388,494-523, crates/overlord/src/config/daemon.rs:420-770, crates/overlord/src/footprint/config.rs:8
- **Evidence**: Some features own their setting ids and defaults in their own module: vigie/config.rs (4 consts), mimic/config.rs (3), watch429/settings.rs (2), plugins/dev.rs, plugins/marketplace.rs, merge/facts.rs (4), merge/policy.rs (2). Others keep theirs in config/stored.rs (20 dotted-id consts, e.g. WATCHERS_INTERVAL used by watcher/store.rs, SWEEPER_RECHECK_SETTING by sweeper/pass.rs, TITLES_MODEL by titles.rs). footprint/config.rs:8 re-exports `pub use crate::config::stored::{FOOTPRINT_DEFAULT, FOOTPRINT_MODEL}` to pretend it owns them. As a result config/ imports merge 29×, vigie 24×, session_access 19×, mimic 12×, plugins 11×, watch429 8× and 16 other modules, while most of those modules import config back (cycles config↔merge, ↔vigie, ↔mimic, ↔plugins, ↔watch429, ↔upgrade…). config/settings.rs also hard-codes per-feature write branches (StaticRow::MimicKey/VigieToken/VigieWebhookKey → mimic::config::write_key, vigie::config::write_token…).
- **Verification**: config/stored.rs:110-130 holds SWEEPER_*, WATCHERS_*, TITLES_*, FOOTPRINT_MODEL and MEMORY_*, while plugins/dev, plugins/marketplace, mimic/config and watch429/settings own their own ids. config/daemon.rs:426-455,696 and config/settings.rs:152-171 then reach back into those modules. footprint/config.rs:8 re-exports config::stored's FOOTPRINT_* constants. That is two conventions plus config↔feature cycles. Moving the constants and dropping the re-export is safe. The session_access rows (settings.rs:164-171, stored.rs:428-444) are in deferred sec-session-isolation and should stay untouched.
- **Impact**: A contributor adding a setting has no single rule for where it goes. A feature's setting lives either in its module or in config/stored.rs, and is listed again in config/settings.rs's section list. Every new feature with a secret or daemon row adds a variant and a match arm in config, so the settings library grows with every feature and is entangled with all of them.
- **Refactor direction**: Pick one convention. Either each feature exports a `settings()` spec list (id, default, check, section) that config collects through a registry slice, or all ids and defaults live in config/stored.rs and features only read them. Move WATCHERS_*/SWEEPER_*/TITLES_*/FOOTPRINT_* next to their features (or move vigie/mimic/watch429 ones into config). Drop the footprint re-export, and replace the per-feature StaticRow variants with a write fn carried in the spec.
- **Severity & priority**: Medium · priority 40 · confidence 0.6
- **Status**: deferred: sec-api-trust (config/stored.rs)

### `arch-web-3` — Shotgun surgery: dock tab kinds dispatched by string literal in several places

- **Category**: Architecture coherence
- **Pattern**: Shotgun surgery: dock tab kinds dispatched by string literal in several places
- **Location**: web/src/features/dock/Dock.tsx:108-133 (BodyOf); web/src/features/dock/DockTabs.tsx:40-45 (LABEL), 85-110 (closeTab), 196, 228
- **Evidence**: Built-in tabs 'artifacts' | 'brief' | 'files' | 'notifications' are matched separately in BodyOf's switch, the LABEL record, the closeTab if/else chain (closeFiles/closeArtifacts/closeNotifications), the notifications and brief badge branches in the strip, and packages/core dock/state.ts. Dock also imports every tab body (Brief, PluginFrame, SessionPromptTab, TerminalView, FilesTab, NotificationsTab) while files/FilePanel, plugins/PluginFrame, terminal/useOpenTerminal and notify/Bell import dock/DockProvider: bidirectional dock<->files, dock<->plugins, dock<->terminal, dock<->notify.
- **Verification**: The built-in tab literals are matched separately in five places: Dock.tsx:108-133 (BodyOf switch), DockTabs.tsx:41-46 (LABEL), DockTabs.tsx:85-110 (closeTab if-chain) and packages/core dock/state.ts:76-77,222,235-236. The two dispatches do not get the same compile-time safety. Because Tab includes the template ItemTab, a missed case in BodyOf or closeTab falls silently into ItemHost or items.close. LABEL is read through a cast at DockTabs.tsx:160. Bidirectional dock↔files, dock↔plugins, dock↔terminal and dock↔notify imports are verified (FilePanel.tsx:6-8, PluginFrame.tsx:40, useOpenTerminal.ts:5, Bell.tsx:7). The state reducer in core legitimately stays separate, so the 'at least 4 files' figure is slightly overstated.
- **Impact**: Adding or changing a built-in dock tab needs coordinated edits in at least 4 files (core state, Dock.tsx, DockTabs.tsx, a tabs/ body), and a missed branch silently falls through to ItemHost or a non-closing tab.
- **Refactor direction**: Declare one descriptor per built-in tab in features/dock/tabs (label, body component, close action, optional badge) in a single record keyed by tab, and have BodyOf, LABEL and closeTab read from it; plugin screens already follow this via the registry.
- **Severity & priority**: Medium · priority 40 · confidence 0.7
- **Status**: fixed

### `complex-orch-3` — Very long, deeply nested function

- **Category**: Appropriate complexity
- **Pattern**: Very long, deeply nested function
- **Location**: crates/overlord/src/merge/pass.rs: fn run (line 402-635)
- **Evidence**: ~233 lines, estimated cyclomatic complexity ~43 (if/match/&&/|| count), max nesting depth ~9 levels.
- **Verification**: crates/overlord/src/merge/pass.rs:402-635 `SlotsPass::run` is about 233 lines, nested 8-9 levels (Box::pin > async > for key > for t > match adopted > match). The finding overstates the policy part: the decisions live in settlement(), check_slot() and land_slot(), and run() mostly sequences them, so this is a long sequencer, not a crash risk. Medium under the rubric, not high. The per-slot body (lines ~418-600) can be extracted as a helper that keeps the same continue semantics.
- **Impact**: Central merge pass loop; each branch is a distinct merge policy rule so changes risk interacting branches; nesting of 9 is far over the 3 limit and cannot be tested branch by branch.
- **Refactor direction**: Extract each per-slot decision (called/ready/expired/ci state) into named functions returning an outcome enum; use early `continue`/guard clauses to flatten; keep `run` as the sequencing loop.
- **Severity & priority**: Medium · priority 40 · confidence 0.8
- **Status**: fixed

### `complex-rustlib-3` — High cyclomatic complexity + long function

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity + long function
- **Location**: crates/overlord-core/src/prompt_layer.rs: apply (l.212-~315) and delta (l.352-~455)
- **Evidence**: apply: ~100 lines, ~30 branch points, two loops (shipped rules then workspace rules), then placement via `match place` with a pending/seq queue, nesting 3-4 (for > match > match/closure). delta: ~100 lines, ~23 branches. Both mix 'resolve each rule against its row', 'order/place' and 'drop inactive' in one body.
- **Verification**: apply (crates/overlord-core/src/prompt_layer.rs:212-~315) runs about 100 lines in three phases: resolving shipped rules, resolving the workspace's own rules, and an anchor-placement fixpoint loop (l.270-300) nested loop > for > match. The placement loop is a self-contained algorithm that could be extracted and tested on its own. delta is a similar size.
- **Impact**: Layer semantics (the workspace prompt customisation) are only testable end to end through these two functions; each new Place variant or override field adds branches to both.
- **Refactor direction**: Extract `resolve_shipped_rule(s, row) -> Placed`, `resolve_own_rule(row) -> Option<(Place, Placed)>` and `order_by_anchor(seq, pending)` from apply; extract per-field diff helpers (`when_delta`, `text_delta`, `examples_delta`) from delta.
- **Severity & priority**: Medium · priority 40 · confidence 0.6
- **Status**: fixed

### `complex-web-3` — Long function / high parameter count

- **Category**: Appropriate complexity
- **Pattern**: Long function / high parameter count
- **Location**: web/src/features/chat/Composer.tsx:114-597 Composer
- **Evidence**: Single memo component of ~483 lines, 18 props (abort,session,busy,chat,cited,compact,deliver,disabled,project,onRewound,prediction,prompt,setCited,startNew,stopped,ticket,view); ~14 hook calls, ~12 if, ~23 &&/|| and ~31 ternaries; one if-branch nested at 505 (kind === "folder") inside JSX handler.
- **Verification**: Composer at Composer.tsx:114-597 is about 483 lines with 17 props. It already composes many hooks (useAttachments, useArmedStop, useBuiltins, useChipEditor, useSend, useCompletions, useGhost), which weakens the 'cannot be exercised piece by piece' claim. Draft persistence (the mounted/lastSaved refs and the save effect at 142-149 and 258-272) and a long JSX tree are still inline, so splitting it further is worthwhile but medium, not high.
- **Impact**: Sending, attachments, chips, builtins, route/delivery, drafts persistence and rendering all live in one body; cannot be exercised piece by piece.
- **Refactor direction**: Move draft persistence + mount tracking into a useComposerDraft hook, the send/clear wiring into useSend's owner, and split the JSX into ComposerInput, ComposerToolbar and ChipRow; bundle chat/prompt/deliver/abort/startNew/compact into one `actions` prop.
- **Severity & priority**: Medium · priority 40 · confidence 0.6
- **Status**: deferred: sec-api-trust (web/src/features/chat/**)

### `design-web-2` — Duplicated logic (DRY): hand-rolled external store

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): hand-rolled external store
- **Location**: web/src/features/cats/store.ts:7-28; web/src/features/reading/reading.ts:18-31; web/src/features/theme/colourTheme.ts:26-39; web/src/features/notify/WorkSlot.tsx:12; web/src/pwa.ts:28
- **Evidence**: Five modules each declare `const listeners = new Set<() => void>()` plus identical `notify()` (loop calling each listener) and `subscribe(listener)` (add, return delete) for useSyncExternalStore. Three of them (cats, reading, colourTheme) additionally repeat the same localStorage pattern: `if (writeStored(KEY, value)) notify()` and a module-level `cached = { raw, parsed }` snapshot re-parsed when readStored(KEY) changes.
- **Verification**: The same `listeners` Set plus notify/subscribe code is written out in cats/store.ts:7-28, reading/reading.ts:18-31, theme/colourTheme.ts:26-39, notify/WorkSlot.tsx:12-21 and pwa.ts:28-64. Three of these files also repeat the same `cached {raw, parsed}` snapshot and the `if (writeStored(...)) notify()` pattern. Each copy is only about 10 lines, so the leverage is moderate.
- **Impact**: A fix to the store contract (e.g. reacting to the `storage` event from other tabs, or snapshot caching for useSyncExternalStore) has to be applied in 3-5 places and they can drift.
- **Refactor direction**: Add to web/src/lib/storage.ts a small `createStoredStore(key, parse)` returning { get, set, subscribe, use } (cached snapshot + listeners), and a bare `createListeners()` for the non-storage ones (WorkSlot, pwa); have each module build on it, keeping its exported functions unchanged.
- **Severity & priority**: Medium · priority 40 · confidence 0.75
- **Status**: fixed (listener scaffolding)

### `state-daemon-1` — Singleton with mutable state / hidden side effect

- **Category**: State management
- **Pattern**: Singleton with mutable state / hidden side effect
- **Location**: crates/overlord/src/config/settings.rs :: SLOTS, register_slot, slot, slots (lines 82-108)
- **Evidence**: `static SLOTS: RwLock<BTreeMap<Slot, Arc<dyn SlotSource>>>` is a process-wide mutable registry. Its only production writer is `cli::registry(env)` (crates/overlord/src/cli/mod.rs:816), a function whose name and return type (`Result<Registry, Error>`) give no sign that it mutates settings state. Which rows the settings API returns, and which ids it can write or unset (`slot_rows`, `slots()`), depend on whether that call has already happened in the process. Because of this, three test modules each re-register the slot by hand before every fixture: tests/api_settings.rs:109, tests/config_settings.rs:1222 and tests/vigie_settings.rs:39. The comment at config_settings.rs:1220 says every test must register the same sources so that parallel tests never see another slot's rows. The enum `Slot` has a single variant (`Schedules`).
- **Verification**: `static SLOTS` (config/settings.rs:83) has one production writer, `cli::registry` (cli/mod.rs:816), and three test modules (api_settings.rs:109, config_settings.rs:1222, vigie_settings.rs:39) register it again by hand. The comment at config_settings.rs:1220 says this is to avoid cross-test interference. The module doc (settings.rs:9-10) shows the registry is a deliberate inversion that lets the cron layer fill a config slot, and the daemon handler is itself registered inside `registry()`, so production always registers it. What remains is a real but moderate hidden-initialisation-order problem. A fix would mean threading the slot map through the settings API wiring in api/, which is deferred.
- **Impact**: The settings page's content depends on ambient initialisation order. If the daemon or any new entry point builds the settings API without going through `cli::registry`, the Schedules rows and their writer disappear and nothing fails. Every new test that touches settings must remember the global registration. Tests cannot register a different source without racing the other tests in the same process.
- **Refactor direction**: Build the slot map once at the composition root (where `cli::registry` / daemon compose runs) and pass it as an `Arc<BTreeMap<Slot, Arc<dyn SlotSource>>>` field of the settings deps that the API and verbs already receive. `rows`/`set_setting`/`unset` then take it as a parameter. Tests construct their own map in the fixture instead of writing to a process global. Behaviour is unchanged: the same CronSettings source fills the same slot.
- **Severity & priority**: Medium · priority 40 · confidence 0.6
- **Status**: deferred: sec-api-trust + sec-session-isolation (config/settings.rs, cli/mod.rs)

### `dead-daemon-1` — Unreferenced exports (left over from a removed feature)

- **Category**: Dead code
- **Pattern**: Unreferenced exports (left over from a removed feature)
- **Location**: crates/overlord/src/date_parse.rs: cursor_of (l.34), utc_day (l.40), utc_iso (l.49-77)
- **Evidence**: rg -w across crates/: cursor_of and utc_day are referenced only in src/tests/date_parse.rs; utc_iso only in src/tests/{date_parse,api_events,ci_main_pass}.rs. Their doc comments say they serve 'the channels and the scout's tracker' (module doc l.1) and 'Slack's day-granular after:', but there is no channels module in lib.rs and migration 47 (overlord-db/src/migrations.rs:146) moved scout cursors to Vigie. Only date_parse() of this module has production callers (api/session_tree.rs, api/transcript.rs, ci_main/github.rs).
- **Verification**: crates/overlord/src/date_parse.rs:34-68 defines cursor_of, utc_day and utc_iso. A grep over crates/ finds callers only in src/tests/date_parse.rs, plus utc_iso in tests/api_events.rs:431,901 and tests/ci_main_pass.rs:102. The module doc at l.1 still names the channels and the scout tracker, and no such module exists. This is dead code, not duplication, so the rating drops to low.
- **Impact**: About 45 lines of Python-compatible float/ISO rendering plus their tests are maintained for consumers that no longer exist, and the module doc points readers to a subsystem that was removed.
- **Refactor direction**: Delete cursor_of, utc_day and utc_iso and their tests in src/tests/date_parse.rs. Swap the two test call sites that build fixture timestamps with utc_iso for overlord_core::state::iso_millis or a literal. Update the module doc so it describes only date_parse.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `dead-orch-1` — Test-only module compiled into the production binary

- **Category**: Dead code
- **Pattern**: Test-only module compiled into the production binary
- **Location**: crates/overlord/src/rpc/mod.rs:13 (`pub mod fake;`), crates/overlord/src/rpc/fake.rs (625 lines: FakeHost, FakeRpc, FakeChild)
- **Evidence**: rpc/mod.rs declares `pub mod fake;` with no #[cfg(test)]. Every importer of `crate::rpc::fake` is in test code: node/{approval,follow,move,run,session}/tests.rs, rpc/remote/tests.rs, rpc/remote/fake_node.rs (#[cfg(test)] at remote.rs:755), and the #[cfg(test)] modules in rpc/busy.rs:65, processes/host.rs:88, processes/loop_.rs:221 and session_host.rs:478. The module doc says it also serves `tests/it`, but crates/overlord/tests holds only `fixtures/`, and overlord-testkit and examples/ do not reference it. Its siblings rpc/remote/fake_node.rs, mesh_bridge/fake_daemon.rs and node/node_vault/fake.rs are all gated with #[cfg(test)].
- **Verification**: rpc/mod.rs:13 declares `pub mod fake;` with no cfg gate. All ~42 importers of crate::rpc::fake are test code: src/tests (gated by `#[cfg(test)] mod tests` at lib.rs:77), node/*/tests.rs, cfg(test) blocks in busy.rs, processes/host.rs, loop_.rs and session_host.rs:478, and remote/fake_node.rs. Nothing outside crates/overlord/src imports it, crates/overlord/tests holds only fixtures/, and fake.rs:3 still mentions `tests/it`. This is a single unused module that adds binary size and confuses readers. It risks no runtime failure, so low rather than medium.
- **Impact**: 625 lines of fake session host ship in every release build. Readers have to check whether production paths use it, and its stale doc points to a test suite that no longer exists.
- **Refactor direction**: Gate it like its siblings: `#[cfg(test)] pub(crate) mod fake;` in rpc/mod.rs, and remove the `tests/it` mention from its module doc. Behaviour is unchanged because only cfg(test) code imports it.
- **Severity & priority**: Low · priority 40 · confidence 0.85
- **Status**: fixed

### `arch-rustlib-3` — God module: core::state mixes five unrelated concerns and knows every subsystem's files

- **Category**: Architecture coherence
- **Pattern**: God module: core::state mixes five unrelated concerns and knows every subsystem's files
- **Location**: crates/overlord-core/src/state.rs (StateDir lines 109-195, time helpers 197-345, LogSink 220-240, api_port 346, open_lock_file 355)
- **Evidence**: Module doc: 'The state dir, the test guard, the log sink, lock files and time helpers'. 33 pub items: StateDir plus subsystem-specific path getters (session_host_store, api_token_file, mimic_key_file, vigie_token_file, vigie_webhook_key_file, web_enroll_token_file, node_identity_file, node_snapshots_dir, node_transcripts_dir, node_approval_runs_dir, panel_dir); date formatting (TZ, timestamp, hhmm, iso, iso_millis, parse_ts with a hand-written days-from-civil); a thread-local log sink for the telemetry subscriber; api_port; open_lock_file. Importers in overlord/overlord-db use it as a grab bag: StateDir 46 files, iso 38, parse_ts 7, iso_millis 7, open_lock_file 6, hhmm 5, api_port 4, log sink 4. Time formatting sits here while crate::clock exists for time.
- **Verification**: state.rs mixes unrelated concerns: time formatting and parsing (TZ, timestamp, hhmm, iso, iso_millis, parse_ts, 197-345), a thread-local log sink (224-240), api_port (346), open_lock_file (355) and StateDir. Part of the finding fails: the subsystem path getters (138-195) are deliberately kept beside SECRET_FILES (97-107), which the guard (guard/rules/channels.rs:12) and api/files.rs consume, so moving them out is unjustified and touches deferred areas (sec-guard-gaps / sec-api-trust). The time, lock and log split is safe.
- **Impact**: Every new subsystem that stores a file adds a getter to the base crate (core changes for a mimic/vigie/node feature), the module touched by ~100 files has several reasons to change, and readers looking for time formatting do not find it beside Clock.
- **Refactor direction**: Split by concern without changing behaviour: core::time (TZ, timestamp, hhmm, iso, iso_millis, parse_ts) next to clock; core::lock (open_lock_file); move LogSink to the telemetry side or a core::log module; keep StateDir with the generic path/resolve/refuse_live, and move each subsystem's file name to its owning module (e.g. mimic, vigie, node) as a function over StateDir::path(); re-point imports.
- **Severity & priority**: Medium · priority 38 · confidence 0.6
- **Status**: deferred: sec-guard-gaps + sec-session-isolation (overlord-core state.rs)

### `complex-daemon-8` — High cyclomatic complexity parser

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity parser
- **Location**: crates/overlord/src/date_parse.rs: pub fn date_parse (l.78-163)
- **Evidence**: ~86 lines, ~31 decision points (sign branches, optional month/day/time/seconds/fraction/offset, range checks) in one function with 8 mutable locals.
- **Verification**: crates/overlord/src/date_parse.rs:78-163 `date_parse` is one ~85-line body with about 30 branches: year sign, optional month/day, the T/time/seconds/fraction parts, range checks, the offset match and the local-time fallback. These are separable grammar stages, the first `rest.done()` returns early, and `Scan` already exists to share between them. The CC>15 rubric applies.
- **Impact**: Each grammar part is only testable through the full string; an unusual offset or 24:00 case needs reading the whole function.
- **Refactor direction**: Split into parse_date(&mut Scan) -> Option<(year,month,day)>, parse_time(&mut Scan) -> Option<(h,m,s,ms)>, parse_offset(&mut Scan) -> Option<Option<i64>>, then combine.
- **Severity & priority**: Medium · priority 38 · confidence 0.65
- **Status**: fixed

### `complex-orch-4` — Very long, deeply nested function

- **Category**: Appropriate complexity
- **Pattern**: Very long, deeply nested function
- **Location**: crates/overlord/src/swarm/pr_facts.rs: fn refresh_due_prs (line 398-619)
- **Evidence**: ~221 lines, CC ~46, nesting depth ~7, mixes selecting due PRs, fetching from GitHub, diffing facts and persisting.
- **Verification**: crates/overlord/src/swarm/pr_facts.rs:398-619 `refresh_due_prs` is about 220 lines in clear phases: select due PRs (lines ~403-422), build plans, collect what to ask, read GitHub, adopt repo ids, then record. The same `match &p.lookup { Branch|Number => repo, Unreadable => ... }` extraction is written 3 times (around lines 460, 492, 530, 563). This is a long function with duplication, not a runtime risk: medium.
- **Impact**: Mixed abstraction levels (I/O, selection, persistence) in one body; hard to test the due-selection or persistence independently.
- **Refactor direction**: Split into select_due, fetch_facts, apply_facts steps; flatten with early continues.
- **Severity & priority**: Medium · priority 38 · confidence 0.8
- **Status**: fixed

### `design-daemon-3` — Speculative Feature (YAGNI) / hidden global registry

- **Category**: Design principle adherence
- **Pattern**: Speculative Feature (YAGNI) / hidden global registry
- **Location**: crates/overlord/src/config/settings.rs:1-10 (module doc), 47-117 (Slot, SlotSource, SLOTS, register_slot, slot, slots, slot_rows); registration in crates/overlord/src/cli/mod.rs:816-819 (registry)
- **Evidence**: A process-global `static SLOTS: RwLock<BTreeMap<Slot, Arc<dyn SlotSource>>>` plug-in registry with a one-variant enum `Slot { Schedules }` and a single implementation (cron::settings::CronSettings). The module doc still promises 'Three are filled ... Schedules (11) and Scout (14)', neither a third nor Scout exists. The only registration is a side effect inside the CLI's `registry(env)` constructor.
- **Verification**: settings.rs:47-117 is a static RwLock registry whose Slot enum has one variant (Schedules). Its module doc at lines 9-10 still promises 'Three... Schedules (11) and Scout (14)', which is stale. The only production registration is a side effect in cli::registry at cli/mod.rs:816. The daemon does start through that registry (main.rs:14), so production behaviour is fine today. The indirection likely exists to keep config from depending on cron, which is a layering choice; the doc is plainly misleading. Three test files call register_slot and would need updating.
- **Impact**: Any code path that reads settings without first having built the CLI registry (a test, a future entry point) silently gets no schedule rows (`slot_rows` returns empty) instead of an error; the indirection (trait objects, RwLock, default no-op methods) serves one consumer and the doc misleads readers about extension points that don't exist.
- **Refactor direction**: Pass the cron rows source explicitly (a field on the settings deps or a parameter of `settings`/`set_setting`) wired at the daemon/CLI composition root, or, if the config→cron dependency is acceptable, call cron::settings directly; drop the static registry and fix the module doc.
- **Severity & priority**: Medium · priority 38 · confidence 0.6
- **Status**: deferred: sec-api-trust + sec-session-isolation (config/settings.rs, cli/mod.rs)

### `arch-daemon-5` — Inverted layering: daemon subsystems depend on the HTTP layer for non-HTTP domain logic

- **Category**: Architecture coherence
- **Pattern**: Inverted layering: daemon subsystems depend on the HTTP layer for non-HTTP domain logic
- **Location**: crates/overlord/src/watcher/run.rs:23 (use crate::api::transcript::{Role, blob_dir, entries_of}); crates/overlord/src/plugins/transcript.rs:11; crates/overlord/src/lavish/capability.rs:13-14 (api::auth::base64url, api::auth::sessions::live_session); crates/overlord/src/plugins/frame.rs:24
- **Evidence**: Session-transcript parsing (api/transcript.rs: 'the one place a UI-facing path parses the agent's format', built on session_files::cursor) lives under api/, and the watcher loop and plugins import it from there. A base64url helper sits in api/auth/mod.rs and lavish and plugins import it. watcher → api 2 refs, lavish → api 5, plugins → api 5, while api depends on all three, which makes cycles.
- **Verification**: watcher/run.rs:23 and watcher/calibration.rs:498 import api::transcript. lavish/capability.rs:13-14 and plugins/frame.rs:24 import api::auth::base64url. plugins/transcript.rs:11 imports api::transcript. Non-HTTP subsystems therefore depend on the HTTP layer. The fix means moving code out of crates/overlord/src/api/, which is deferred: sec-api-trust.
- **Impact**: The watcher's (an LLM loop's) reading of transcripts is coupled to the HTTP surface: a change to api's route-facing transcript types reaches the watcher, and transcript parsing cannot be reused or tested without pulling in api.
- **Refactor direction**: Move the format-parsing half of api/transcript.rs (entries_of, Role, blob_dir) under session_files/ (e.g. session_files::transcript) and keep only response shaping in api. Move base64url to overlord-core or a small util module. Since api/ is being changed by sec-api-trust, schedule this after that ticket lands.
- **Severity & priority**: Medium · priority 35 · confidence 0.8
- **Status**: deferred: sec-api-trust (the fix moves code out of api/)

### `clarity-rustlib-4` — Inconsistent terminology / misleading module name: `state`

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology / misleading module name: `state`
- **Location**: crates/overlord-core/src/state.rs (hhmm l.210, iso l.242, iso_millis l.251, parse_ts l.273, set_log_sink/log_sink l.231-238, api_port l.346, open_lock_file l.355) vs crates/overlord-core/src/clock.rs and crates/overlord-db/src/state/
- **Evidence**: The module doc reads 'The state dir, the test guard, the log sink, lock files and time helpers.' Besides StateDir, `state` holds wall-clock formatting and parsing (hhmm, iso, iso_millis, parse_ts, days_from_civil, the Europe/Paris TZ), a thread-local log sink, and the API port lookup. The time code sits apart from clock.rs, which owns every 'now'. In the sibling crate, `overlord_db::state` means something unrelated: the event-sourced fact log, fold and projector.
- **Verification**: crates/overlord-core/src/state.rs:1 says itself that it holds 'the state dir, the test guard, the log sink, lock files and time helpers'. Time formatting and parsing (timestamp, hhmm, iso, iso_millis, parse_ts, days_from_civil, TZ, at l.197-340), a thread-local log sink (l.226-238) and api_port (l.346) sit next to StateDir and the live-state guard. That is several unrelated concerns in one module, which the rubric rates medium. But about 50 files import state::iso, state::parse_ts and similar, and some of them are in deferred areas: crates/overlord/src/api/routes/* (sec-api-trust) and session_host.rs (sec-session-isolation). A clean cutover would have to edit those imports. deferred: sec-api-trust, sec-session-isolation.
- **Impact**: `state::hhmm` and `state::api_port` don't say where they belong, so a reader looking for time formatting checks clock.rs first. The two `state` modules also mean different things across crates, which makes imports and conversations ambiguous.
- **Refactor direction**: Move the time formatting and parsing functions (timestamp, hhmm, iso, iso_millis, parse_ts, days_from_civil, TZ) into clock.rs or a new `time` module, and the log sink next to telemetry use (for example a `log_sink` module). Keep only StateDir, the live-state guard and the state-dir constants in `state` (optionally renamed `state_dir`). Re-point the imports; behaviour is unchanged.
- **Severity & priority**: Medium · priority 35 · confidence 0.7
- **Status**: deferred: sec-guard-gaps + sec-session-isolation (overlord-core state.rs)

### `complex-daemon-6` — High cyclomatic complexity / deep nesting

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity / deep nesting
- **Location**: crates/overlord/src/processes/pass.rs: fn plan_queue (l.235-342)
- **Evidence**: ~108 lines, ~20 decision points; classification loop nests for → match known → Err → if/else-if/else, and the same running/waiting push logic is written twice (error path and normal path) with different `held` flags.
- **Verification**: processes/pass.rs:235-342 `plan_queue` has a classification loop nesting for → match session → match known → Err → if/else-if/else. The Running/Waiting push construction is written twice: once in the error arm (`load_of(&request.command, &[])`, held: true) and once in the normal path (with `ranked_for`, held: false). The two copies differ intentionally, so the duplication is partial. Decision points come to roughly 16-20, so medium fits the rubric.
- **Impact**: Duplicated Running/Waiting construction diverges easily; the 'unknown session' policy is buried in a match arm.
- **Refactor direction**: Extract `fn classify(one, deps) -> Placement` (Stale|Foreign|Kill|Service|Running|Waiting{held}) and let the loop just push into buckets.
- **Severity & priority**: Medium · priority 35 · confidence 0.6
- **Status**: fixed

### `complex-daemon-9` — High cyclomatic complexity parser

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity parser
- **Location**: crates/overlord/src/tool_pins.rs: pub fn read (l.173-256)
- **Evidence**: ~85 lines, ~25 decision points; line splitting, kind/version/checksum validation, attr continuation parsing, and 6 cross-field rules (accept, plugins, binary checksum, npm checksum, duplicates) in a for-loop body nested 4-5 deep.
- **Verification**: crates/overlord/src/tool_pins.rs:173-256 `read`: a single loop body splits the fields, parses kind/version/checksum, groups `key=value` continuation words (match + let-else at nesting 4) and applies 5 cross-field rules (accept, plugins, binary/app checksum, npm checksum, duplicate name). CC is above 15, and the attribute grouping can be extracted without changing behaviour.
- **Impact**: Adding a pin rule means editing a long loop; the key=value word grouping is untestable alone.
- **Refactor direction**: Extract parse_attrs(words) -> Result<BTreeMap,_>, parse_checksum(&str), and validate_pin(&Pin, existing)->Result.
- **Severity & priority**: Medium · priority 35 · confidence 0.6
- **Status**: fixed

### `complex-orch-12` — Long function, 6 params

- **Category**: Appropriate complexity
- **Pattern**: Long function, 6 params
- **Location**: crates/overlord/src/merge/train.rs: fn register_carried (line 353-493)
- **Evidence**: ~140 lines, 6 params, CC ~35, depth ~5.
- **Verification**: `register_carried` (crates/overlord/src/merge/train.rs:353-493) loops over about 10 refusal guards (state, repo, base, carries_any, verdict…) before its INSERT and events, so cyclomatic complexity is about 20, above 15. The finding's param-bundling advice is off: there are no repo/base/pr params. Extracting a `refuse_uncarriable(db,key,train,s)` function is the clean fix. It has 2 callers (train.rs:348, 1342) plus the CLI (cli/merge.rs:1256).
- **Impact**: Validation and persistence mixed.
- **Refactor direction**: Extract validate and persist steps; bundle repo/base/pr params.
- **Severity & priority**: Medium · priority 35 · confidence 0.7
- **Status**: fixed

### `complex-web-4` — Long function / mixed concerns

- **Category**: Appropriate complexity
- **Pattern**: Long function / mixed concerns
- **Location**: web/src/features/chat/Transcript.tsx:201-491 Transcript
- **Evidence**: ~290-line component with 14 hook calls, 9 ifs, ~15 &&/|| and ~14 ternaries; nested closures anchored/sessionRow render ask cards, ticket cards, groups; 14 props; deepest nesting (454, `if (log !== null)`) sits inside a JSX callback at 20 columns of indent.
- **Verification**: Transcript at Transcript.tsx:201-491 takes 14 props. The model is already in useTranscriptModel, but the sessionRow kind dispatch (around 233-268) and scroll/anchor state (the sends effect, the kept-row ref, keepTopRow at around 273-310) sit inline next to the JSX. That mixes two concerns, which is medium.
- **Impact**: Row-kind rendering, scroll/anchoring, history paging and streaming are intertwined; adding a row kind edits the main body.
- **Refactor direction**: Lift sessionRow into a TranscriptRow component dispatching on row.kind/entry.role (small switch), and extract scroll/anchor logic into a hook.
- **Severity & priority**: Medium · priority 35 · confidence 0.6
- **Status**: deferred: sec-api-trust (web/src/features/chat/**)

### `design-daemon-4` — SRP Violation

- **Category**: Design principle adherence
- **Pattern**: SRP Violation
- **Location**: crates/overlord/src/upgrade/run.rs:1-1206 (non-test part)
- **Evidence**: ~1200 lines of production code in one module own at least five reasons to change: the `overlord upgrade` verb (resolve, upgrade, cancel_run, rollback_run, request_hand_off, record_pin), the apply sequence (upgrade_to, Flip, await_health, commit_upgrade, roll_back), Vigie lifecycle (vigie_seen, vigie_version, ensure_vigie, restore_vigie, pinned_vigie), launchd control (kickstart, kickstart_label, place_job_script, templates, plan_templates) and HTTP calls to overlordd (health_commit, quiesce_daemon); 2389 lines with tests, the largest file in the slice.
- **Verification**: upgrade/run.rs is 2389 lines, with roughly 1200 of non-test code. It mixes the CLI verb entry points, the apply/rollback sequence, Vigie lifecycle, launchd plist control and HTTP calls to overlordd. Those are several unrelated concerns, but splitting them is a pure move with no behaviour change.
- **Impact**: Changes to Vigie management, launchd plist handling or the CLI verb all land in the same file and test module, raising merge conflicts and making the apply sequence hard to read end to end.
- **Refactor direction**: Split along the existing seams: `upgrade/apply.rs` (Flip, upgrade_to, health/commit/roll_back), `upgrade/vigie.rs` (vigie_* functions, VigieSeen), `upgrade/launchd.rs` (kickstart*, templates, plan_templates, place_job_script), leaving run.rs with the verb entry points; pure moves, no behaviour change.
- **Severity & priority**: Medium · priority 35 · confidence 0.65
- **Status**: deferred: sec-node-hardening (upgrade/**)

### `design-rustlib-3` — Speculative generality (YAGNI): generic event-sourcing machinery for a single entity

- **Category**: Design principle adherence
- **Pattern**: Speculative generality (YAGNI): generic event-sourcing machinery for a single entity
- **Location**: crates/overlord-db/src/state/ (kinds.rs EntityTable L15-46 and Entity L49-75, fold.rs, projector.rs, replay.rs, seed.rs, shadow.rs; ~1,900 LOC)
- **Evidence**: kinds.rs's module doc says only the `upgrade` entity is followed: subject and queue were removed (state/mod.rs doc: 'The subject entity ... and the queue entity ... are gone'). Even so, `EntityTable` is an enum with one variant (`ALL: [EntityTable; 1]`), `Entity` has one variant `Upgrade { id }`, and every match in name/live_table/table/to_value/projector::shadow_table/shadow::owner_of is single-arm. A generic fold (fold.rs Folded keyed by string id, evolve, fold_all), a shadow projection plus shadow_diff grouped `ByOwner`, replay_check/rebuild and seed_new are all kept for that one table. Outside the crate, the only consumers are crates/overlord/src/upgrade/store.rs and doctor.rs.
- **Verification**: kinds.rs:15-55 has single-variant EntityTable and Entity, with ALL: [_;1], and the module doc says only upgrade is followed. The generic layer serves one entity, and outside the crate only doctor.rs:13 and upgrade/store.rs:13 use it. Collapsing it means rewriting the persisted fact and shadow layer, which handles stored data and doctor replay/rebuild. That is not a low-risk, behaviour-preserving refactor.
- **Impact**: Each change to how upgrades are stored has to go through a generic entity/row/JSON layer: rows are a `serde_json::Map`, bodies are parsed by hand, and a shadow table is diffed by owner. A concrete upgrade store could be much smaller. Readers also have to understand an abstraction built for three entities to maintain one.
- **Refactor direction**: Collapse the entity enums into upgrade-specific types: drop EntityTable/Entity in favour of an upgrade id, and drop the `ByOwner` grouping and the single-arm matches. Fold upgrade_fold.rs, fold.rs and projector.rs into one upgrade fact store with typed columns. Keep replay_check/rebuild only as far as doctor.rs needs them. Bring back a generic layer only when a second followed entity appears.
- **Severity & priority**: Medium · priority 35 · confidence 0.6
- **Status**: declined: collapsing the one-entity fact/shadow layer rewrites persisted-data code (doctor replay/rebuild): not a low-risk behaviour-preserving refactor

### `dead-orch-3` — Unreferenced exports (merge train queries and mutators)

- **Category**: Dead code
- **Pattern**: Unreferenced exports (merge train queries and mutators)
- **Location**: crates/overlord/src/merge/train.rs:186 `carried_slots`, :1032 `trains_of`, :1490 `drop_member`
- **Evidence**: `rg -w` across crates/ finds only the definitions. `drop_member` is a guarded wrapper over `drop_carried`, but cli/merge.rs:1324 calls `drop_carried` directly. Its twin `refresh_head` (:1476) is used by train_pass.rs:335. `trains_of` sits next to the used `open_trains_of`, and `carried_slots` next to the used `carrying_slot_rows`.
- **Verification**: train.rs:186 `carried_slots`, :1032 `trains_of` and :1490 `drop_member` have no callers anywhere in crates/. cli/merge.rs:1324 calls `drop_carried` directly, bypassing the `current_slot` guard that `drop_member` adds (train.rs:1498), so the unused wrapper also misleads about the refusal rules. Deleting it preserves behaviour. Routing the CLI through the guard would be a separate behaviour change.
- **Impact**: Three unused functions in a 1501-line module. `drop_member` also suggests the CLI drop goes through the `current_slot` guard when it does not, which misleads anyone reasoning about refusal rules.
- **Refactor direction**: Delete the three functions. If the `current_slot` guard is meant to apply to `merge train drop`, route cli/merge.rs through `drop_member` instead; that is a separate behaviour decision.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `dead-rustlib-2` — Production-unreachable function kept alive only by tests

- **Category**: Dead code
- **Pattern**: Production-unreachable function kept alive only by tests
- **Location**: crates/overlord-core/src/github.rs: branch_pr (lines 476-494)
- **Evidence**: The only callers outside the definition are 9 call sites in crates/overlord-core/src/tests/github.rs (lines 94-266) plus a doc link from url_pr (line 551). No caller exists in overlord, overlord-db, overlord-testkit or anywhere else in non-test code: the daemon reads pull requests with url_pr (pins_pass.rs:26, swarm/waits.rs:737) and the batched GraphQL reader in merge/gh_batch.rs.
- **Verification**: github.rs:477 `branch_pr` is called only from crates/overlord-core/src/tests/github.rs (9 call sites) and named in url_pr's doc link (github.rs:551). Production reads pull requests through url_pr (pins_pass.rs:26, swarm/waits.rs:737). It is one unused function, so low severity. Migrating its parsing tests onto url_pr is behaviour-preserving.
- **Impact**: About 20 lines of gh CLI code plus a 9-test suite are maintained for a code path production never takes. Those tests are also the main coverage of the PR_FIELDS/pull_request_of parsing that url_pr really uses, so the live path is tested only indirectly through a dead entry point.
- **Refactor direction**: Move the parsing tests in tests/github.rs onto url_pr, which shares PR_FIELDS and pull_request_of, then delete branch_pr and update url_pr's doc comment.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: deferred: scoped-github-credential (overlord-core github.rs)

### `complex-orch-1` — High parameter count (12) in swarm dispatch

- **Category**: Appropriate complexity
- **Pattern**: High parameter count (12) in swarm dispatch
- **Location**: crates/overlord/src/swarm/dispatch.rs: async fn start (line ~500)
- **Evidence**: start takes 12 parameters (s, exec, key, d, to, worktree, on_node, pane, notice, head, todos, handoff), ~100 lines, nesting depth ~5 (match arm -> if -> ...). `d: &Dispatch` already exists as a bundle but worktree/on_node/pane/notice/head/todos/handoff still travel alongside it.
- **Verification**: crates/overlord/src/swarm/dispatch.rs:500-608 `start` takes 12 parameters under #[allow(clippy::too_many_arguments)], ~110 lines, and has one caller (dispatch.rs:426). worktree, on_node, pane, notice, head, todos and handoff travel next to `d: &Dispatch`. The move-into-worktree step at lines 518-543 could be pulled out on its own. Dispatch is ticket dispatch, not session spawn or permissions.
- **Impact**: Call sites are positional and easy to transpose (several adjacent &str); the function is hard to unit-test without building all twelve inputs.
- **Refactor direction**: Introduce a `StartPlan` struct (worktree, on_node, pane, notice, head, todos, handoff) built by the caller, or move the fields into Dispatch; split the 'move to worktree / ready' step into its own helper.
- **Severity & priority**: Medium · priority 30 · confidence 0.85
- **Status**: deferred: sec-session-isolation + sec-api-trust (swarm/dispatch.rs)

### `complex-orch-7` — Long function with deep nesting

- **Category**: Appropriate complexity
- **Pattern**: Long function with deep nesting
- **Location**: crates/overlord/src/swarm/stack.rs: fn problems_with (line 406-588)
- **Evidence**: ~182 lines, 5 params, CC ~40, nesting depth ~7.
- **Verification**: crates/overlord/src/swarm/stack.rs:406-588 `problems_with` is about 180 lines. It runs fatal shape checks through `stop` (lines 425-460), then per-part scope and disabled-rule checks, rule-id collisions, placeholder and template checks (lines 476-575), and dangling references, nested up to about 5-6 levels. The doc comment at line 395 fixes the check order. Splitting it into per-check helpers that keep the stop-vs-accumulate semantics is feasible. Long and multi-concern, but no runtime risk: medium.
- **Impact**: Collects many unrelated problem kinds in one nested body; adding a check means editing an arrow-shaped function.
- **Refactor direction**: One checker fn per problem kind pushing into a Vec<Problem>; flatten with guard clauses.
- **Severity & priority**: Medium · priority 30 · confidence 0.75
- **Status**: fixed

### `arch-orch-4` — Inverted layering: a domain module depends on the CLI layer

- **Category**: Architecture coherence
- **Pattern**: Inverted layering: a domain module depends on the CLI layer
- **Location**: crates/overlord/src/swarm/assembly.rs:16,39-40 (tool_role); crates/overlord/src/cli/tools.rs:26-52 (Role, Role::of)
- **Evidence**: `swarm/assembly.rs` imports `crate::cli::tools::Role` just to call `ToolRole::of(Some((role, role == Profile::Lead)))`. `cli::tools::Role` is also imported from outside cli by api/routes/{commands,mcp,prompts,role_access}.rs, api/system_prompt.rs, guard/{host,node_exec,session}.rs and prompts/mod.rs. `Role` is a mapping over `crate::profile::Profile` plus an is-main flag, and carries the per-role MCP instruction text (Role::instructions).
- **Verification**: swarm/assembly.rs:16,39-41 imports cli::tools::Role only to map a Profile, and Role (cli/tools.rs:24-80) is a Profile mapping plus instruction text. Some claims are inaccurate: guard/host.rs:22 and node_exec.rs:28 import tool_for/tool_name, not Role. The recompilation argument is moot within a single crate. Moving Role beside Profile with a re-export from cli::tools avoids touching the deferred importers in api/ and guard/.
- **Impact**: swarm and guard, which sit below the CLI, depend on a CLI table module. cli::tools in turn uses the verb Registry, so swarm -> cli -> swarm is a cycle. Changing a CLI tool table can force recompiling and re-reviewing session assembly and guard code.
- **Refactor direction**: Move `Role` (the enum, `of`, `name`, `ALL`) into crate::profile or a small `role` module beside Profile; leave only the tool table and `instructions` text in cli/tools.rs. Update the importers in swarm, guard, api and prompts.
- **Severity & priority**: Low · priority 30 · confidence 0.6
- **Status**: deferred: sec-node-hardening (cli/tools.rs)

### `clarity-orch-1` — Inconsistent terminology

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology
- **Location**: crates/overlord/src/merge/slots.rs:530-600 (ticket_id_of, ticket_label, slug_of_ticket, ticket_session_of vs subject_pr_of); crates/overlord/src/swarm/worktree.rs:337-345 (subject_branch, subject_worktree); crates/overlord/src/swarm/reassign.rs:133 (reassign_subject); crates/overlord/src/swarm/start.rs:133 (start_ticket)
- **Evidence**: The same entity (a row of the `subjects` table keyed by slug) is called `ticket` in ticket_id_of/ticket_label/slug_of_ticket/ticket_session_of and `subject` in the adjacent subject_pr_of (slots.rs:591), and the section header reads `the slots of a work ticket (`subjects`)`. Across the slice: `ticket` ~549 occurrences, `subject` ~191. `subject` is also used for an unrelated concept, a notice's subject line: Slot::subject (slots.rs:203), CiRed::subject (ci_red.rs:94), TaskLinkNotice::subject (link_notice.rs:162).
- **Verification**: slots.rs:527-593 uses `ticket_*` (ticket_id_of, ticket_label, slug_of_ticket, ticket_session_of) right next to `subject_pr_of` for the same `subjects` row. `Slot::subject` (slots.rs:203) means a notice's subject line. swarm/worktree.rs:337/345 and reassign.rs:133 also use `subject_*`. This is naming inconsistency, so low under the rubric. The renames touch many callers (cli/review.rs, cli/subject.rs, merge/attach.rs, swarm/dispatch.rs, pr_facts.rs, pr_set.rs, table.rs, tests) and part of swarm, but a mechanical rename keeps behaviour. Spawn/dispatch-adjacent files in swarm overlap the sec-session-isolation area, so reassign/start/dispatch should wait for that ticket.
- **Impact**: A reader cannot tell from a name whether `subject_*` and `ticket_*` functions address the same record, and `subject` is overloaded with message subject lines; finding every helper for a ticket needs two searches.
- **Refactor direction**: Use the domain word `ticket` for the entity in all Rust identifiers (subject_pr_of -> ticket_pr_of, subject_worktree -> ticket_worktree, subject_branch -> ticket_branch, reassign_subject -> reassign_ticket), keeping `subjects` only as the SQL table name; rename notice-line helpers to `notice_subject`/`subject_line` so the word keeps one meaning.
- **Severity & priority**: Low · priority 30 · confidence 0.7
- **Status**: fixed outside off-limits files (`ticket_*` names; old names aliased for cli/merge.rs, swarm/dispatch.rs, swarm/pr_facts.rs)

### `clarity-rustlib-2` — Magic strings: a state read back by matching error message prefixes

- **Category**: Code clarity
- **Pattern**: Magic strings: a state read back by matching error message prefixes
- **Location**: crates/overlord-core/src/exec.rs: Ran::program_missing (l.222-227) vs spawn_error (l.317-331)
- **Evidence**: program_missing decides 'the program does not exist' with `self.err.starts_with("Executable not found") || self.err.starts_with("ENOENT:")`. Those prefixes are the human-readable messages spawn_error formats 100 lines further down (`format!("Executable not found in $PATH: ...")`, `format!("ENOENT: no such file or directory, posix_spawn ...")`). Nothing ties the two sets of literals together, and a test (crates/overlord/src/model/mod.rs:465) builds a Ran with the bare text "ENOENT: no such file or directory" so that it matches.
- **Verification**: program_missing (exec.rs:224-226) does parse prefixes of the messages spawn_error builds (exec.rs:323, 326), with nothing linking the two sets of literals. But a rewording would not fail 'quietly'. The tests answers_127_for_a_binary_it_cannot_start (exec.rs:912-918) and only_a_program_that_does_not_exist_is_missing (exec.rs:937-945) pin the exact message and program_missing() against a real spawn, so either change breaks a test. That makes it a low coupling issue, not medium. Shared constants are a safe fix. A typed field on Ran would also need the test fixtures that build Ran from text to be updated (model/mod.rs:465, catalog/tests.rs:367, tests/omp_readiness.rs:62).
- **Impact**: If someone rewords a user-facing error message in spawn_error, program_missing quietly returns false and callers treat a missing binary as a program that ran and failed. The coupling can't be seen from either function.
- **Refactor direction**: Name the two prefixes as constants that both spawn_error and program_missing use. Better still, record the spawn failure kind as a typed field on Ran (e.g. `missing_program: bool`, set in cannot_start), so program_missing stops parsing text. Behaviour stays the same.
- **Severity & priority**: Low · priority 30 · confidence 0.55
- **Status**: deferred: sec-guard-gaps + sec-session-isolation (overlord-core exec.rs)

### `clarity-web-1` — Inconsistent terminology

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology
- **Location**: web/src/features/sessions/SessionsPage.tsx::SessionsPage/SESSIONS_VIEW (l.35-60); web/src/routes/_authed/tasks.tsx::Tasks; web/src/features/sessions/TicketPanel.tsx::TicketPanel (l.1-21, 230-258); web/src/features/inbox/InboxPage.tsx:143 taskLinkOf; web/src/features/inbox/TodoPanel.tsx:55-69 taskLink/task
- **Evidence**: The same entity has four names in the web slice. The /tasks route (routes/_authed/tasks.tsx) renders `SessionsPage` with `SESSIONS_VIEW` from features/sessions/, while that page's own doc says 'No row is a session'. Its props mix `hrefOfTicket`, the search param `task`, and the URL comment '?ticket= is now ?task='. TicketPanel takes `r: SubjectRow`, reads `r.subject` as `TableTicket`, opens `TaskMenu`, and its doc mixes 'ticket', 'task menu' and 'Tasks page'. Inbox names the same link `taskLink`/`taskLinkOf(s: TableTicket)` with doc 'The carrying ticket's session chat'. Word counts in web/src (non-test): ticket* 327, task* 282, subject* 62.
- **Verification**: Part of this holds. routes/_authed/tasks.tsx renders SessionsPage and SESSIONS_VIEW from features/sessions, and SessionsPage.tsx:35-41 itself says 'No row is a session', so the page and constant names are misleading. The ticket/task split is deliberate: packages/core/src/vocab.ts:8-14 keeps the internal term id `ticket` and maps it to the configurable user word `task`. Renaming everything to Task would break that convention, so this is low naming friction, not medium.
- **Impact**: A reader cannot tell from names whether a task, ticket, subject and session-row are one entity or several. A search for one word misses most of the code for the feature, so a change to the Tasks page has to be found under 'sessions', 'ticket' and 'subject' files.
- **Refactor direction**: Pick the user-facing word (the route and page title say 'Task') as the web glossary term. Rename SessionsPage→TasksPage, SESSIONS_VIEW→TASKS_VIEW, features/sessions→features/tasks, hrefOfTicket→hrefOfTask, TicketPanel/TicketHistory/TicketLinks→Task*, and align the doc comments. Keep the generated API type names (TableTicket, SubjectRow in packages) and map them at the boundary. Behaviour unchanged.
- **Severity & priority**: Low · priority 30 · confidence 0.55
- **Status**: partly fixed

### `complex-daemon-3` — Parameter count + data clump

- **Category**: Appropriate complexity
- **Pattern**: Parameter count + data clump
- **Location**: crates/overlord/src/watcher/run.rs: fn skip (l.382, 9 params, allow(too_many_arguments)); crates/overlord/src/watcher/store.rs: record_success (l.~257, 9 params, allow) and record_skip (7)
- **Evidence**: `skip(&db,key,slug,&row,session_file,cursor,interval,deps,now)` is called 3 times from tick with the same db/key/slug/row/interval/deps/now prefix; record_success passes db,key,slug,value,session_file,cursor,model,next,now. Lint is silenced instead of grouped.
- **Verification**: run.rs:382-401 `skip` has 9 params under `#[allow(clippy::too_many_arguments, reason = "a skip carries the row it keeps")]` and is called 3 times from `tick` (around lines 110, 122, 154) with the same db/key/slug/row/interval/deps/now prefix. store.rs:254-257 `record_success` is also allow-silenced. Two adjacent `Option<&str>` params (session, cursor) can be swapped silently. This is a data clump with a documented reason, so low rather than medium.
- **Impact**: Positional string/Option arguments (session_file vs cursor, both Option<&str>) are easy to swap silently; each call site is 10 lines.
- **Refactor direction**: Introduce a `TickCtx { db, key, slug, row, interval, deps, now }` and a `Keep { session_file, cursor }` value; pass those.
- **Severity & priority**: Low · priority 30 · confidence 0.7
- **Status**: fixed

### `dead-daemon-7` — Production pub items referenced only from tests

- **Category**: Dead code
- **Pattern**: Production pub items referenced only from tests
- **Location**: crates/overlord/src/mimic/models_yml.rs: read_listed (l.124-145); crates/overlord/src/secrets/mod.rs: require_secret (l.153-157); crates/overlord/src/cron/scheduler.rs: job_ids (l.242); crates/overlord/src/lavish/runtime.rs: handoff_keys (l.556); crates/overlord/src/mesh_bridge.rs: proxy_of (l.489)
- **Evidence**: rg -w across crates/: every non-definition reference is in a tests path: read_listed in src/tests/mimic_{models_yml,sync,upgrade}.rs; require_secret in src/tests/secrets.rs; job_ids in src/tests/{cron,daemon_loops}.rs; handoff_keys in src/tests/lavish_runtime.rs; proxy_of in mesh_bridge/tests.rs and node/mesh_relay/tests.rs. None is gated with #[cfg(test)], unlike the TestSdk helpers in telemetry/otel.rs, which are.
- **Verification**: Five pub items have callers only in tests: read_listed (mimic/models_yml.rs:125; callers in tests/mimic_*), require_secret (secrets/mod.rs:154; tests/secrets.rs), job_ids (cron/scheduler.rs:242; tests/cron.rs and daemon_loops.rs), handoff_keys (lavish/runtime.rs:556; tests/lavish_runtime.rs) and proxy_of (mesh_bridge.rs:489; mesh_bridge/tests.rs and node/mesh_relay/tests.rs). Gating them with #[cfg(test)] keeps every test caller compiling, and read_listed is hand-written, not generated.
- **Impact**: These items compile into the overlord and overlordd binaries and read as production API. read_listed alone is about 20 lines of YAML parsing with no production reader, so future changes to the models.yml shape have to keep a test-only parser in step.
- **Refactor direction**: Gate each with #[cfg(test)], as telemetry/otel.rs does for its test seams, or move the helper into the test module that uses it. Behaviour is unchanged.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: partly fixed; read_listed deferred: sec-session-isolation

### `dead-orch-2` — Unreferenced exports (merge slot queries)

- **Category**: Dead code
- **Pattern**: Unreferenced exports (merge slot queries)
- **Location**: crates/overlord/src/merge/slots.rs:363 `queue_slots`, :372 `slots_of_slug`
- **Evidence**: `rg -w queue_slots crates` and `rg -w slots_of_slug crates` each return only the definition line, with no call in production or test code. Both wrap `slots_where` with a fixed WHERE clause, next to the live `live_slots`.
- **Verification**: merge/slots.rs:363 `queue_slots` and :372 `slots_of_slug` are thin `slots_where` wrappers, and a word-bounded grep across crates/ finds only their definitions. They are dead code next to the live `live_slots` at :355. Two small unused functions count as low by the rubric.
- **Impact**: Two dead SQL queries in a 2886-line module. Readers looking for the right slot query have to tell apart look-alike readers that nothing uses.
- **Refactor direction**: Delete both functions.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `dead-rustlib-3` — Unreferenced export with private helpers

- **Category**: Dead code
- **Pattern**: Unreferenced export with private helpers
- **Location**: crates/overlord-core/src/pyfloat.rs: float_or_null (lines 59-83), is_decimal (85-108), skip_digits (9-13)
- **Evidence**: `rg -w float_or_null crates` matches only the definition and the module's own #[cfg(test)] tests (lines 120, 149-160). The only outside use of the module is py_float_repr in crates/overlord/src/date_parse.rs:4. is_decimal and skip_digits are called only from float_or_null, so all three (about 50 lines) are reachable only from tests.
- **Verification**: pyfloat.rs:60 `float_or_null`, together with its private helpers is_decimal (86) and skip_digits (10), is referenced only by the module's own tests. Production uses only py_float_repr. js_trim keeps many other callers (github.rs, http.rs, levels.rs, config/*), so removing these leaves it in use. The cited lines are off by one but the substance holds.
- **Impact**: A ported Python float parser with its own regex-equivalent grammar is maintained and tested, but nothing parses floats with it. Because it is pub in a library crate, rustc's dead_code lint can't report it.
- **Refactor direction**: Delete float_or_null, is_decimal and skip_digits along with the float_or_null_is_python_float test. Keep py_float_repr. Check whether json::js_trim then loses its last caller.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `dead-rustlib-4` — Unreferenced export (no caller anywhere, including tests)

- **Category**: Dead code
- **Pattern**: Unreferenced export (no caller anywhere, including tests)
- **Location**: crates/overlord-core/src/github.rs: open_prs (lines 518-547), OpenPrJson (505-512), OPEN_PR_LIMIT (515-516)
- **Evidence**: `rg -w open_prs crates` matches only line 519. OpenPrJson and OPEN_PR_LIMIT are used only inside open_prs. OpenPr itself stays alive because crates/overlord/src/merge/gh_batch.rs:251 and :505 build OpenPr values from its own batched GraphQL reply, which replaced this per-repo `gh pr list` read.
- **Verification**: github.rs:519 `open_prs` has no caller anywhere in the repo, tests included. OpenPrJson (508) and OPEN_PR_LIMIT (516) are used only inside it. OpenPr itself is still used by merge/gh_batch.rs, store/task_links.rs and swarm/pr_set.rs, so it should stay in core rather than move into gh_batch.
- **Impact**: About 40 lines describe a second, unused way to list open PRs, including a 300-PR limit, next to the one the merge code really uses. A reader looking for 'how are open PRs read' finds the wrong one first.
- **Refactor direction**: Delete open_prs, OpenPrJson and OPEN_PR_LIMIT. If OpenPr now belongs only to merge/gh_batch.rs, consider moving it there (it keeps the same fields).
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: deferred: scoped-github-credential (overlord-core github.rs)

### `state-rustlib-1` — Mutable global (process-wide flag set after initialization)

- **Category**: State management
- **Pattern**: Mutable global (process-wide flag set after initialization)
- **Location**: crates/overlord-core/src/state.rs :: static FORBIDDEN (l.112), StateDir::forbid (l.124-126), refuse_live (l.36-41)
- **Evidence**: `static FORBIDDEN: AtomicBool` is written once by `StateDir::forbid()`, called from another crate (crates/overlord/src/client.rs:163, only when `own_process`), and read by `refuse_live`, which every `StateDir::resolve` and `Db::open`/`Db::open_*` path calls (crates/overlord-db/src/lib.rs:341, 381). The module header says 'every function takes the `Env` it resolves against', yet `refuse_live(path, env)` returns a different result for the same `(path, env)` depending on this hidden flag. There is no reset, and no test calls `StateDir::forbid` (rg finds only the client.rs call site), because setting it would make every later `Db::open` in the same test binary fail.
- **Verification**: crates/overlord-core/src/state.rs:112-126: `static FORBIDDEN: AtomicBool` is set once by `StateDir::forbid()` (only caller crates/overlord/src/client.rs:163, and only when `own_process`). It is read at the top of `refuse_live` (l.36-41), which `StateDir::resolve` and overlord-db/src/lib.rs:341,381 call. The outcome therefore depends on hidden process-wide state, and no test exercises it. The doc comments state the design on purpose and it is a single one-way flag, so this is friction rather than a measurable maintenance cost: low, not medium.
- **Impact**: The client-side refusal ('the client never opens overlordd's state') is untested in process, and the outcome of `refuse_live`/`Db::open` cannot be read from their signatures. Any future in-process test or embedding that runs the client path with `own_process = true` permanently disables state access for the whole process.
- **Refactor direction**: Carry the client marker in the value every path already receives: have `client.rs` mark the `Env` it builds (e.g. an `Env` field or a reserved variable set with `Env::with`) and make `refuse_live` read it from `env`; keep the static only if a path re-reads `Env::process()`, and in that case add a test-only scoped guard that clears it, so the refusal gets a unit test.
- **Severity & priority**: Low · priority 30 · confidence 0.6
- **Status**: deferred: sec-guard-gaps + sec-session-isolation (overlord-core state.rs)

### `complex-orch-2` — High parameter count (12) + deep nesting in supervisor child wiring

- **Category**: Appropriate complexity
- **Pattern**: High parameter count (12) + deep nesting in supervisor child wiring
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: fn wire (line ~384)
- **Evidence**: wire has 12 parameters (self, session, entry_id, child_id, pid, process, stdin, queued, stdout, stderr, ...), ~92 lines, nesting depth ~7 inside spawned task closures.
- **Verification**: crates/overlord/src/rpc/supervisor/child.rs:384-466 `wire` takes self plus 11 arguments: session, entry_id, child_id, pid, process, stdin, queued, stdout, stderr, stderr_ring, exited. It spawns 4 task closures, and the stdout reader is nested about 6 levels deep (spawn > loop > match > match). Each task body is short and has one caller, so naming the tasks and grouping the IO arguments into a struct is cheap and keeps behaviour.
- **Impact**: Wiring of IO streams plus lifecycle ids in one signature; any new stream/id widens every caller; closures nested in closures make the task logic hard to follow or test.
- **Refactor direction**: Group (stdin, stdout, stderr, queued) into a `ChildIo` struct and (session, entry_id, child_id, pid) into a `ChildIdent`; extract each spawned task body (stdout pump, stderr pump, writer, exit waiter) into a named async fn.
- **Severity & priority**: Medium · priority 28 · confidence 0.75
- **Status**: deferred: sec-session-isolation (rpc/supervisor)

### `complex-orch-13` — Long function, 7 params

- **Category**: Appropriate complexity
- **Pattern**: Long function, 7 params
- **Location**: crates/overlord/src/merge/train_pass.rs: fn settle_member (line 242-362)
- **Evidence**: 120 lines, 7 params, CC ~23, depth ~4.
- **Verification**: `settle_member` (crates/overlord/src/merge/train_pass.rs:242-362) takes 7 params, is 120 lines, and branches on train_merged, then on train_holds, then on view.state, with cyclomatic complexity about 18. It has only one call site (train_pass.rs:530), so a MemberCtx struct would bring little. Splitting the train-merged branch into its own function would do more.
- **Impact**: Wide signature, positional calls.
- **Refactor direction**: Introduce a `MemberCtx` struct.
- **Severity & priority**: Medium · priority 28 · confidence 0.65
- **Status**: fixed

### `arch-orch-5` — Business/authorization rules inside CLI handlers (feature envy) with duplicated checks

- **Category**: Architecture coherence
- **Pattern**: Business/authorization rules inside CLI handlers (feature envy) with duplicated checks
- **Location**: crates/overlord/src/cli/merge.rs own_ticket:58-73, ticket_slug:76-86, orchestrator checks at :860,:946,:967,:1171,:1325,:1417, reviewer-owns-ticket check at :403-405; cli/review.rs:132; cli/mod.rs (1206 LOC)
- **Evidence**: cli/merge.rs (1817 LOC) decides who may touch a slot (own_ticket compares caller, main_name and ticket_session_of), resolves ticket ids, and compares `orchestrator_name(db, key) == caller` at 4 separate sites (:967, :1171, :1325, :1417) plus require_orchestrator at 2 more (:860, :946). cli/review.rs:132 repeats the 'ticket_session_of == caller' check. The handlers also define their own `lock` helper (cli/merge.rs:55, cli/subject.rs:35; a third in merge/slots.rs:2630) that duplicates `Swarm::db()`.
- **Verification**: The claims are overstated. cli/merge.rs:967 and :1325 read orchestrator_name to route notices, not to authorize, and :860/:946 already go through the require_orchestrator_caller/require_revoker wrappers. The real duplication is the 'main or orchestrator' predicate at :1171-1172 and :1416-1417, plus the own-ticket check at cli/merge.rs:405 and cli/review.rs:132. The `fn lock` one-liner exists in 20+ modules (caller.rs:71, cron/index.rs:173, jobs/queue.rs:47…), which is a deliberate locality convention, so it is not a defect.
- **Impact**: Authorization rules for merge slots are spread across the CLI layer in several copies; the next role or ownership rule must be changed at 6+ sites in one file and in cli/review.rs. The same rules cannot be reused by the MCP and API paths without calling CLI code.
- **Refactor direction**: Add one `caller_may_touch_slot` / `is_orchestrator_caller` function in merge (next to require_orchestrator) and have cli/merge.rs and cli/review.rs call it. Use a single shared db-lock helper (Swarm::db or a free fn in store) instead of three copies. Then split cli/merge.rs by verb group (slots, trains, grants).
- **Severity & priority**: Low · priority 28 · confidence 0.5
- **Status**: fixed (cli/review.rs part)

### `design-orch-5` — Interface segregation gap: Backend trait carries node-placement methods most implementors no-op

- **Category**: Design principle adherence
- **Pattern**: Interface segregation gap: Backend trait carries node-placement methods most implementors no-op
- **Location**: crates/overlord/src/rpc/backend.rs trait Backend (L27-~205): node_of, nodes, links, place, ask_approval, unplace, unlink, parked, choose_offline (L80-~150)
- **Evidence**: `Backend` declares about 30 methods. Nine of them concern remote nodes and ship defaults that return None/empty, do nothing, or refuse with "this session host runs sessions on this machine only". Production implementors are Supervisor (rpc/supervisor/mod.rs), OnRuntime (rpc/on_runtime.rs), FakeHost (rpc/fake.rs), RemoteBackend and Routed (rpc/remote.rs). Only the node-aware backends (rpc/remote.rs) give the node group real behaviour; the local ones inherit refusals for close to a third of the interface.
- **Verification**: rpc/backend.rs:81-148 defines node_of/nodes/links/place/ask_approval/unplace/unlink/parked/choose_offline as documented default no-ops or refusals; only rpc/remote.rs (RemoteBackend:462-508, Routed:709-746) overrides them. session_host.rs:186-211 repeats the same pattern. The defaults are a deliberate, documented design. Deferred: sec-node-hardening and sec-session-isolation, because the trait touches crate::node and session_host.rs.
- **Impact**: Every local backend and test double carries a node surface it cannot honour. Callers cannot tell from the type whether `place` is supported and learn it only at runtime through a refusal. Changing the node API means editing the session-host trait that all session operations depend on.
- **Refactor direction**: Move the node group into a separate `NodePlacement` trait implemented by Routed/RemoteBackend, and expose it from Backend as `fn nodes(&self) -> Option<&dyn NodePlacement>` (None for local hosts). Callers then branch once on availability instead of interpreting refusal strings.
- **Severity & priority**: Medium · priority 25 · confidence 0.6
- **Status**: deferred: sec-node-hardening + sec-session-isolation (rpc Backend trait, session_host.rs)

### `arch-web-5` — Misplaced component creating a dock<->table cycle

- **Category**: Architecture coherence
- **Pattern**: Misplaced component creating a dock<->table cycle
- **Location**: web/src/features/table/panelParts.tsx:22 (DockSlot); web/src/features/dock/Dock.tsx:28
- **Evidence**: DockSlot ('The right dock's place beside any page') is defined in table/panelParts.tsx and used only by features/dock/Dock.tsx:257; panelParts.tsx:11 imports useDockOrNull from dock/DockProvider. The only reason dock imports table is this component.
- **Verification**: DockSlot is defined at table/panelParts.tsx:22 and used only by dock/Dock.tsx:28,257. panelParts.tsx:11 imports useDockOrNull from dock/DockProvider, which creates the dock↔table cycle. Moving it also means updating the ALLOWED entry in dock/sidePanelGuard.test.ts:31. That test's second case requires moved files to leave the list, so this is a rename of the allowed path, not a weakening of the guard.
- **Impact**: Dock and table depend on each other; the dock's slide animation lives in the table folder where nobody looking at the dock would find it.
- **Refactor direction**: Move DockSlot into features/dock/DockSlot.tsx and import it from Dock.tsx; panelParts keeps Fact/usePanelFocus/usePanelSteps.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `arch-web-9` — Shared ask widgets owned by the home feature, creating home<->workspace cycle

- **Category**: Architecture coherence
- **Pattern**: Shared ask widgets owned by the home feature, creating home<->workspace cycle
- **Location**: web/src/features/home/NeedsBand.tsx; web/src/features/home/NeedsYou.tsx:38 (AskRow); web/src/features/workspace/Alerts.tsx:14
- **Evidence**: NeedsBand is imported by workspace/Alerts.tsx and chat/OwnerAsks.tsx; AskRow by chat/OwnerAsks.tsx and notify/Centre.tsx. home/NeedsYou.tsx:20-21 imports AskMain/sessionNames from workspace/Alerts and WorkspacePage from workspace/Page.
- **Verification**: NeedsBand (home/NeedsBand.tsx:14) is imported by workspace/Alerts.tsx:14 and chat/OwnerAsks.tsx:6. AskRow (home/NeedsYou.tsx:38) is imported by chat/OwnerAsks.tsx:7 and notify/Centre.tsx:11. home/NeedsYou.tsx:20 imports AskMain/sessionNames from workspace/Alerts, so home and workspace import each other. Moving the shared ask widgets to features/asks is behaviour-preserving.
- **Impact**: The home page is a dependency of chat, notify and workspace; changing the home layout risks the chat ask list and the notification centre.
- **Refactor direction**: Move NeedsBand and AskRow to features/asks (which already owns ask UI) or components/panel, leaving NeedsYou as the home page only.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: deferred: sec-api-trust (features/asks, chat/OwnerAsks.tsx)

### `complex-web-11` — Long function

- **Category**: Appropriate complexity
- **Pattern**: Long function
- **Location**: web/src/features/settings/roles/PartEditor.tsx:465-640 RuleRow (also BlockField 200-313, RuleFields 313-418)
- **Evidence**: RuleRow is ~175 lines; BlockField ~113; RuleFields ~105; file is 824 lines with 8 components of 100+ lines each. PartEditor itself spans 719-824.
- **Verification**: RuleRow (PartEditor.tsx:465-640, ~175 lines) does mix a header row, history, a callout and the edit form with save and delete actions. The claim of '8 components of 100+ lines' is false: only BlockField (200-313), RuleFields (313-418), RuleRow and PartEditor (719-824) exceed 100. SharedPanel, DraftMoved, useField, GeneratedRuleRow and NewRule are 31-79 lines. A long function alone rates low.
- **Impact**: Editing one rule kind requires reading a 175-line component with inline field handlers.
- **Refactor direction**: Split RuleRow into header, kind-specific field groups and actions; move file into PartEditor/ directory with one file per row type.
- **Severity & priority**: Low · priority 25 · confidence 0.6
- **Status**: fixed

### `dead-daemon-2` — Unreferenced exported constant

- **Category**: Dead code
- **Pattern**: Unreferenced exported constant
- **Location**: crates/overlord/src/upgrade/release.rs: POLL_SECONDS (l.25-31)
- **Evidence**: rg -w POLL_SECONDS crates/ returns only the definition: neither production code nor tests use it. The release poll reads config::daemon::RELEASE_POLL_DEFAULT and its setting directly.
- **Verification**: upgrade/release.rs:31 defines POLL_SECONDS. A grep over crates/ finds no use besides the definition. Its doc implies it drives the poll, which is misleading.
- **Impact**: The doc comment ('upgrade.release-poll-seconds at its code default') suggests this is the value the poll uses, which sends readers to a constant nothing reads.
- **Refactor direction**: Delete POLL_SECONDS and its #[allow] attribute.
- **Severity & priority**: Low · priority 25 · confidence 0.95
- **Status**: deferred: sec-node-hardening (upgrade/**)

### `dead-daemon-3` — Unreferenced exported constant

- **Category**: Dead code
- **Pattern**: Unreferenced exported constant
- **Location**: crates/overlord/src/mimic/config.rs: SETUP_DEFAULT_URL (l.25-26)
- **Evidence**: rg -w SETUP_DEFAULT_URL crates/ returns only the definition, and web/src does not reference it. The doc says 'What the setup form offers first', but the URL http://localhost:8787 is written out separately in config/daemon.rs:693 and mimic/config.rs:65.
- **Verification**: mimic/config.rs:26 defines SETUP_DEFAULT_URL, and nothing in crates/ or web/src references it. The literal http://localhost:8787 is repeated instead in config/daemon.rs:693 and mimic/config.rs:65.
- **Impact**: The constant looks like the single source of the default Mimic URL, but every real use repeats the literal, so changing the constant changes nothing.
- **Refactor direction**: Delete the constant. Alternatively, keep it and use it in the two format strings that repeat the literal, so the constant is real.
- **Severity & priority**: Low · priority 25 · confidence 0.9
- **Status**: deferred: sec-session-isolation (mimic/**)

### `dead-orch-4` — Superseded helper plus stale module doc

- **Category**: Dead code
- **Pattern**: Superseded helper plus stale module doc
- **Location**: crates/overlord/src/merge/facts.rs:597 `overlap`; module doc facts.rs:5
- **Evidence**: `rg -w overlap crates` finds only the definition and prose. The facts.rs:5 doc says a base calls two slots at once only when their files are disjoint (`overlap`), but the check that runs is `shared_change` in merge/slots.rs:1891. It repeats the same `a.files.iter().find(|f| b.files.contains(f))` test inline and falls back to declared areas.
- **Verification**: facts.rs:597 `overlap` has no caller. The module doc at facts.rs:5 cites it as the disjointness rule, but the rule that runs is `shared_change` at slots.rs:1895, which repeats the `files.iter().find(|f| b.files.contains(f))` test inline and falls back to declared areas. Deleting the function and repointing the doc preserves behaviour.
- **Impact**: The module doc sends readers to a function that is never called, while the real rule lives elsewhere, and the file-intersection logic exists twice.
- **Refactor direction**: Delete `overlap` and point the facts.rs doc at `slots::shared_change`.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `dead-rustlib-6` — Unreferenced export reachable only from its own tests

- **Category**: Dead code
- **Pattern**: Unreferenced export reachable only from its own tests
- **Location**: crates/overlord-core/src/http.rs: sse_json (lines 292-304)
- **Evidence**: The doc comment says "Python's `_sse_json`". `rg -w sse_json crates` matches only the definition and the inline tests at http.rs:676 and 698-708. No crate (overlord, testkit, node-proto) calls it.
- **Verification**: http.rs:293 `sse_json` has no feature gate and is referenced only by the inline tests (http.rs:676, 698-708). No search outside crates/ finds a caller either.
- **Impact**: A ported SSE-reply parser is kept and tested but never parses a reply, so its tests guard nothing that ships.
- **Refactor direction**: Delete sse_json and its test assertions in the http.rs tests module.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `design-web-3` — Duplicated logic (DRY): element width hook

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): element width hook
- **Location**: web/src/features/usage/UsageForecast.tsx:18 :: useWidth vs web/src/lib/useWidth.ts:7 :: useWidth
- **Evidence**: Both hooks measure `el.getBoundingClientRect().width`, guard `typeof ResizeObserver === "undefined"`, observe the element and disconnect on cleanup; the local copy differs only by rounding, clamping to MIN_WIDTH and a DEFAULT_WIDTH fallback, and shadows the shared lib hook's name.
- **Verification**: UsageForecast.tsx:18 declares a local useWidth that shadows lib/useWidth.ts:7. It measures the same thing but uses useEffect and a 456 px default. It also differs on purpose: it ignores a measured width of 0 and keeps the last value, where the lib hook would report 0 (clamped to 240). Only these two copies exist, so this is low. The fix must keep the zero-width guard, for example `width && width > 0 ? Math.max(MIN, Math.round(width)) : DEFAULT`, which would also drop the last-good width.
- **Impact**: Two implementations of the same measurement with the same name; a fix in lib/useWidth (it uses useLayoutEffect, the copy uses useEffect, so the forecast first paints at the default width) does not reach the forecast chart.
- **Refactor direction**: Use lib/useWidth in UsageForecast and derive the chart width as `Math.max(MIN_WIDTH, Math.round(width ?? DEFAULT_WIDTH))` at the call site; delete the local hook.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: fixed

### `react-core-3` — RC-04 Effect used to reset or mirror state that render can derive

- **Category**: react-core
- **Pattern**: RC-04 Effect used to reset or mirror state that render can derive
- **Location**: web/src/features/chat/Composer.tsx:273-278; web/src/features/files/highlight/useHighlight.ts:36-69; web/src/features/files/useObjectUrl.ts:5-14; web/src/lib/useWidth.ts:8-27
- **Evidence**: Composer.tsx:273-278 `useEffect(() => { if (!busy) setChosen(null) }, [busy])`: the state is cleared by an effect after the commit in which `busy` fell, while `route = deliveryOf(chosen, busy)` (line 136) already receives `busy`. useHighlight.ts:38-39 `useEffect(() => { setBlocks(null); ... }, [text, lang])`: when `text` or `lang` changes, the first render returns the previous text's tokens for the new text; the reset only lands after the commit, so FileBody draws stale blocks for one commit. useObjectUrl.ts:6-9 `if (blob === null) { setUrl(null); return; }` and useWidth.ts:10-12 `if (el === null) { setWidth(null); return; }` both reset state from an effect when their input is null, costing an extra render per transition and returning the previous value for one commit.
- **Verification**: useHighlight.ts:38-39 resets blocks in an effect, so for one commit the hook returns the previous text's tokens for the new text. Composer.tsx:273-278 clears `chosen` from an effect on `busy`. useObjectUrl.ts:7-9 sets url null from an effect. useWidth.ts:10-12 resets in a layout effect, so nothing is painted stale there and only one extra render occurs. The transient staleness is real, and the blast radius is small.
- **Impact**: One extra commit per transition, plus one render where the returned value belongs to the previous input (stale tokens for new text in useHighlight; a revoked object URL still returned by useObjectUrl after the cleanup ran). Low blast radius: each hook has few callers.
- **Refactor direction**: Return a value computed from the inputs instead of resetting: keep `{ text, lang, blocks }` in state in useHighlight and return `blocks` only when `text`/`lang` match the current ones (or key the consumer on them); in useObjectUrl/useWidth return `blob === null ? null : url` / `el === null ? null : width` and drop the null-branch setters; in Composer derive `route` from `chosen` only while `busy` and clear `chosen` in the send path (line 302) that already calls `setChosen(null)`.
- **Severity & priority**: Low · priority 25 · confidence 0.65
- **Status**: partly fixed

### `state-web-2` — Duplicated module-level store scaffolding (listener Set + notify + subscribe + cached snapshot) in five modules

- **Category**: State management
- **Pattern**: Duplicated module-level store scaffolding (listener Set + notify + subscribe + cached snapshot) in five modules
- **Location**: web/src/pwa.ts (lines 27-60); web/src/features/theme/colourTheme.ts (lines 26-60, 123-143); web/src/features/reading/reading.ts (lines 18-60, 87); web/src/features/cats/store.ts (lines 7-80, 174-192); web/src/features/notify/WorkSlot.tsx (lines 11-12, 59)
- **Evidence**: Each module declares its own `const listeners = new Set<() => void>()`, a `notify()`/`changed()` loop, a `subscribe` returning an unsubscribe, a module-level `let cached = { raw, value }` re-parsed when localStorage's raw string changes, and (colourTheme, reading) a `let started = false` once-per-page guard; the bodies are near-identical, differing only in key and parser.
- **Verification**: listener Set + notify + subscribe is repeated in pwa.ts:28, colourTheme.ts:26-41, reading.ts:18-32, cats/store.ts:7-27 and WorkSlot.tsx:12-21, but the finding overstates it: pwa.ts and WorkSlot.tsx are not localStorage-backed, and the cached-raw snapshot appears only in 3 modules; reading.ts does handle 'storage' (line 101), only cats/store.ts lacks cross-tab sync. Repo favours locality, so this is minor duplication.
- **Impact**: Five copies of the same mutable-global store contract (snapshot identity for useSyncExternalStore, storage-event handling, start-once guard) must be kept consistent by hand; a fix to one (e.g. cross-tab 'storage' handling present in colourTheme but not in reading/cats) does not reach the others.
- **Refactor direction**: Extract one `createStoredStore(key, parse)` in web/src/lib (listeners, subscribe, cached snapshot keyed on the raw string, optional storage-event wiring) and make each module a one-line instance exposing its existing named functions and hook.
- **Severity & priority**: Low · priority 25 · confidence 0.5
- **Status**: fixed (listener scaffolding)

### `arch-orch-6` — Flat oversized module / unclear boundaries in swarm

- **Category**: Architecture coherence
- **Pattern**: Flat oversized module / unclear boundaries in swarm
- **Location**: crates/overlord/src/swarm/mod.rs:9-59 (54 `pub mod` lines); largest: part_edit.rs 1621, waiting_on.rs 1366, worktree.rs 1124, waits.rs 999, parts.rs 993, stack.rs 944, reconcile.rs 901
- **Evidence**: swarm is a single flat directory of 54 modules, 22.9k LOC. It mixes at least these groups: ticket/session life (start, stop, restart, restore, reassign, retire_on_close, self_close, sessions_life), briefs (brief, brief_notice, rebrief, handoff), session rules (rules, rule_store, rules_pass), wait and dependency state (waits, waiting_on), git/worktree and build cache (worktree, checkout_guard, build_cache, repo, stack), PR and link facts (pr_facts, pr_set, links, status), alerts and health (alerts, hung, idle, fallback), and prompt parts (parts, part_edit). All are `pub mod`, and the mod.rs header describes only 'later layers add...' for a handful of them.
- **Verification**: swarm/mod.rs:7-58 declares 52 flat `pub mod`s, not 54, and its header (lines 1-5) is a stale build-history note ('Later layers add… (11)') rather than a map. Grouping is a pure file move. spawn.rs and start.rs fall under sec-session-isolation and must stay put (deferred: sec-session-isolation); the other files can be grouped.
- **Impact**: There is no visible boundary between groups, so any module can import any other. The mod.rs doc comment is stale and gives no map. Finding where a behaviour lives takes a scan of 54 names.
- **Refactor direction**: Group the files into 6-8 sub-modules by the families above (e.g. swarm/{life, brief, rules, waits, worktree, pr, alerts, parts}), re-export from swarm/mod.rs, and rewrite the module doc as a map. This is a file move with no behaviour change.
- **Severity & priority**: Low · priority 22 · confidence 0.6
- **Status**: deferred: every sec-* ticket (moves swarm/ files they edit; coordinator: after all sec PRs merge)

### `arch-rustlib-5` — Low cohesion of the shared core crate: single-consumer daemon modules and a node-protocol dependency

- **Category**: Architecture coherence
- **Pattern**: Low cohesion of the shared core crate: single-consumer daemon modules and a node-protocol dependency
- **Location**: crates/overlord-core/src/lib.rs (module list), crates/overlord-core/Cargo.toml (overlord-node-proto dependency), crates/overlord-core/src/placement.rs:22, ticket_card.rs, pyfloat.rs, lines.rs, poll.rs
- **Evidence**: core's lib.rs doc says it holds 'everything the overlord crates share', Cargo description lists 'command tree, env, errors, json, state dir, clock, exec, version'. But several modules have exactly one consumer file in one crate: ticket_card -> overlord/src/api/transcript.rs only, pyfloat -> overlord/src/date_parse.rs only, lines -> overlord/src/rpc/supervisor/child.rs only, poll -> overlord/src/jobs/queue.rs only. placement.rs (daemon session scheduling across nodes, used only by crates/overlord plus a comment in a migration) is the sole reason core depends on overlord-node-proto (`use overlord_node_proto::NodeId`, the only non-test import), so the guard-check path that core exists to serve without tokio now links the node protocol crate.
- **Verification**: core's only non-test overlord_node_proto import is placement.rs:22, and Cargo.toml lists overlord-node-proto as an unconditional dependency, so the guard-check build links it. Each of ticket_card (api/transcript.rs:16), pyfloat (date_parse.rs:4), lines (rpc/supervisor/child.rs:11) and poll (jobs/queue.rs:23) has exactly one consumer. pyfloat, lines and poll are generic utilities (lines and poll sit behind the rt feature), so a single consumer is weak evidence. The placement move touches node/enroll.rs:36 and node-proto: deferred: sec-node-hardening.
- **Impact**: The base crate's dependency surface and rebuild fan-out grow with daemon-only features (every edit to placement or ticket_card recompiles overlord-db and everything depending on core), and the crate boundary no longer tells a reader what is genuinely shared.
- **Refactor direction**: Move single-consumer modules into the module that uses them (ticket_card into overlord::api::transcript, pyfloat into overlord::date_parse, lines into overlord::rpc::supervisor, poll into overlord::jobs, placement's pure rules into overlord::swarm::placement as a pure submodule) and drop overlord-node-proto from core's dependencies; keep core for what overlord-db, the guard and the binary all need.
- **Severity & priority**: Low · priority 22 · confidence 0.6
- **Status**: deferred: sec-node-hardening (placement / node-proto)

### `arch-web-7` — File-level circular import

- **Category**: Architecture coherence
- **Pattern**: File-level circular import
- **Location**: web/src/features/inbox/columns.tsx:24; web/src/features/inbox/pickers.tsx:42
- **Evidence**: columns.tsx imports LevelPicker/StatePicker from ./pickers; pickers.tsx imports LevelBadge and TodoStateBadge from ./columns.
- **Verification**: There is a real import cycle. web/src/features/inbox/columns.tsx:24 imports LevelPicker/StatePicker from ./pickers, and pickers.tsx:42 imports LevelBadge/TodoStateBadge from ./columns (defined at columns.tsx:68 and :108). These are function-level cycles, so nothing breaks at runtime today; the cost is that the layout is tangled.
- **Impact**: Badges used by both are owned by the column definitions, tying the pickers to the table layout module and creating an import cycle.
- **Refactor direction**: Move LevelBadge and TodoStateBadge into features/inbox/badges.tsx imported by both columns.tsx and pickers.tsx.
- **Severity & priority**: Low · priority 22 · confidence 0.85
- **Status**: fixed

### `clarity-daemon-4` — Magic numbers: inline Durations and divisors that control behaviour

- **Category**: Code clarity
- **Pattern**: Magic numbers: inline Durations and divisors that control behaviour
- **Location**: crates/overlord/src/lavish/runtime.rs:574, 582, 620 (also Timing::default 62-65); jobs/queue.rs:444; lavish/adapter.rs:248; lavish/tools.rs:63; mesh_bridge.rs:294; upgrade/queue.rs:187
- **Evidence**: lavish/runtime.rs `lost()` waits `Duration::from_secs(2)` for the server exit and then `Duration::from_secs(1)` after Kill; `shutdown()` repeats `Duration::from_secs(1)` after Kill (620) -- the same 1 s kill grace twice, and a 2 s wait that duplicates Timing.term_after's 2 s default, while Timing otherwise exists to name these waits and be overridden in tests. jobs/queue.rs:444 `(opts.claim_idle / 4).max(Duration::from_secs(1))` hides the heartbeat fraction (4) and floor (1 s). Other inline waits: lavish/adapter.rs:248 (1 s), lavish/tools.rs:63 (5 s), mesh_bridge.rs:294 (5 s), upgrade/queue.rs:187 (1 s sleep). Elsewhere the same crate names such values (daemon/boot.rs PARTIAL_GAP, terminal HANGUP_GRACE).
- **Verification**: lavish/runtime.rs lost() hard-codes 2 s (line 574) and 1 s (582), and shutdown() repeats 1 s after Kill (620). Timing (55-66) already names and defaults term_after and kill_after for these waits. jobs/queue.rs:444 has the inline `/ 4` with a 1 s floor. These are named-constant gaps, low by the rubric.
- **Impact**: Kill-grace and exit-wait values cannot be tuned or faked in tests as term_after/kill_after can, and a reader cannot tell if the 2 s in lost() is meant to be term_after.
- **Refactor direction**: Add `exit_wait` and `kill_grace` fields to lavish Timing (defaults 2 s / 1 s) and use them in lost()/shutdown(); name the heartbeat divisor and floor in jobs/queue.rs as constants; give the other inline waits a named const beside their use.
- **Severity & priority**: Low · priority 22 · confidence 0.8
- **Status**: partly fixed (everything but upgrade/queue.rs)

### `clarity-rustlib-1` — Magic numbers and strings: exit code 127 as an unnamed literal

- **Category**: Code clarity
- **Pattern**: Magic numbers and strings: exit code 127 as an unnamed literal
- **Location**: crates/overlord-core/src/exec.rs: Ran::program_missing (l.225), cannot_start (l.307), FakeExec::run (l.733); crates/overlord-app/src/main.rs:35
- **Evidence**: The literal 127 ('the program could not be started') appears in four production places in the slice with no named constant: `self.code == 127` (exec.rs:225), `Ran::code(127)` (exec.rs:307, 733), `ExitCode::from(127)` (overlord-app main.rs:35). Outside the slice, crates/overlord/src/cli/secret.rs:433 repeats `ran.code == 127 && !ran.timed_out && ran.out.is_empty()` and needs a comment to explain it instead of calling `Ran::program_missing`.
- **Verification**: The literal 127 appears three times in exec.rs without a name: exec.rs:225 in program_missing, exec.rs:307 in cannot_start, and exec.rs:733 in FakeExec. Naming it in that one file is a fair low-level fix. The overlord-app part is refuted: crates/overlord-app/Cargo.toml has no dependencies, so it cannot share an overlord-core constant, and main.rs:35 reports its own exec failure. cli/secret.rs:433 is also not a copy of program_missing. It checks a different, deliberate condition (stdout empty and no timeout, which also covers EACCES, 'not runnable'), so changing it to program_missing() would change behaviour.
- **Impact**: The 'could not start' contract is spread over literals that callers have to recognise, and they test it in different ways (by the code alone or by code and message). A reader cannot tell which 127s are the runner's own answer and which are a child's real exit status.
- **Refactor direction**: Add `pub const CANNOT_START: i32 = 127;` in exec.rs (with one line on why: the shell's 'command not found' code) and use it in cannot_start, program_missing, FakeExec and overlord-app. Point consumers such as cli/secret.rs to `Ran::program_missing()` or the constant.
- **Severity & priority**: Low · priority 22 · confidence 0.6
- **Status**: deferred: sec-guard-gaps + sec-session-isolation (overlord-core exec.rs)

### `clarity-web-2` — Cryptic name with overloaded meaning

- **Category**: Code clarity
- **Pattern**: Cryptic name with overloaded meaning
- **Location**: web/src/features/dock/DockProvider.tsx:141,184 (focus.n); web/src/features/settings/roles/RolesPane.tsx:39 (Reveal.n), 103, 244, 283 (reading.n); web/src/features/prompts/RoleFinalPrompt.tsx:35,45-48 (reveal.n); web/src/features/brief/QuestionBand.tsx:110 (Nudge n); web/src/features/setup/SetupPage.tsx:40 (n)
- **Evidence**: `n` carries three meanings. In four types it is a request counter that tells repeated identical requests apart, and each declaration needs a comment to say so ('a count that tells two openings of the same row apart', 'act when `n` changes'). In QuestionBand's Nudge it is the number of hidden rows. In SetupPage it is a step number. The counter shape `{ what: GeneratedV1; n: number }` is also written out inline three times (RolesPane.tsx:103, 283; RoleFinalPrompt.tsx:35).
- **Verification**: Checked: `n` is a re-trigger counter at DockProvider.tsx:141 (its comment says 'act when `n` changes'), RolesPane.tsx:39/103/244/283 and RoleFinalPrompt.tsx:35/45-48. It is a hidden-row count in QuestionBand.tsx:110 (Nudge) and a step number in SetupPage.tsx:40 (Part). The inline `{ what: GeneratedV1; n: number }` shape appears three times (RolesPane 103 and 283, RoleFinalPrompt 35). These are mechanical local renames plus one shared type.
- **Impact**: A reader of `reveal.n` or `focus.n` has to find the explaining comment before knowing it is a re-trigger nonce and not a count or an index. The repeated inline type can drift between declarations.
- **Refactor direction**: Rename the re-trigger field to `request` or `seq` in DockProvider.focus, Reveal, RoleFinalPrompt.reveal and RolesPane.reading. Declare one `type ReadRequest = { what: GeneratedV1; seq: number }` and reuse it. Rename Nudge's `n` to `hidden` and SetupPage's `n` to `step`.
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: fixed (DockProvider part only)

### `complex-rustlib-2` — High parameter count / data clump

- **Category**: Appropriate complexity
- **Pattern**: High parameter count / data clump
- **Location**: crates/overlord-core/src/http.rs: HttpClient::raw, bytes, send, exchange (l.487-560), send_over_the_network (l.598)
- **Evidence**: Five parameters (method, url, headers, body, timeout) repeated in 5 methods; `raw`/`bytes`/`send` are thin wrappers that only differ in body/reply conversion. exchange has 51 lines, 11 branch points.
- **Verification**: raw, bytes and send (crates/overlord-core/src/http.rs:487-545) repeat the same five positional parameters (method, url, headers, body, timeout) as exchange and send_over_the_network, with method and url both &str. This is a real data clump, but the wrappers are thin and short, and exchange already factors the shared logic. That makes it friction rather than measurable duplicated logic.
- **Impact**: Any change to request shape (e.g. add a header option, retry policy) touches 5 signatures and every caller; positional `&str, &str, &[..], Option<..>, Option<Duration>` is easy to transpose.
- **Refactor direction**: Introduce a `Request { method, url, headers, body, timeout }` struct (builder or struct literal) and have raw/bytes/send take it; exchange/send_over_the_network then take `Request`.
- **Severity & priority**: Low · priority 22 · confidence 0.55
- **Status**: partly fixed (data clump declined: public signature change)

### `complex-web-5` — Long function / many decision points

- **Category**: Appropriate complexity
- **Pattern**: Long function / many decision points
- **Location**: web/src/features/dock/DockTabs.tsx:55-321 DockTabs (closeTab at 85-111, effect at ~70-83)
- **Evidence**: ~266-line component with ~19 ifs, ~21 ternaries, ~13 &&/||; closeTab is an 8-way if/else-if chain on tab kind (files, artifacts, notifications, terminal, prompt, screen, item); a scroll-into-view effect has a 3-way else-if chain with DOM math; ref callbacks nest if/else inside JSX at depth 5.
- **Verification**: closeTab at DockTabs.tsx:86-111 is a 7-way if/else chain, and a 3-way scroll effect sits at 70-83. Most tab kinds are prefix predicates (isTerminalTab, isPromptTab, isScreenTab) with different call shapes, so the proposed lookup table is not a clean fit, and the chain is not duplicated anywhere (closeNotifications is called only here and in Bell.tsx:16). Extracting the scroll effect is the only clear gain, so low.
- **Impact**: Each new tab kind edits the chain; the scroll effect and close dispatch are untestable without rendering the strip.
- **Refactor direction**: Extract closeTab into a `closerFor(dock)` function keyed by tab kind (lookup table), extract the scroll effect into useRevealActiveTab, and render each tab as a DockTab component.
- **Severity & priority**: Low · priority 22 · confidence 0.5
- **Status**: fixed

### `design-rustlib-4` — Unnecessary indirection (KISS): overlapping request entry points and reply types

- **Category**: Design principle adherence
- **Pattern**: Unnecessary indirection (KISS): overlapping request entry points and reply types
- **Location**: crates/overlord-core/src/http.rs :: client::HttpClient::{json, request, raw, bytes, send} (L449-543) and RawReply/BytesReply/Reply (L356-388)
- **Evidence**: Five public methods wrap the same private `exchange`, each with 4-5 positional args (method, url, headers, body, timeout). `json` only picks GET/POST and calls `request`. `send` calls `raw`, then drops every header except Retry-After. `raw` and `bytes` differ only in lossy UTF-8 decoding. Three reply structs carry overlapping fields (status + headers + String body; status + headers + Vec<u8> body; status + retry_after + String body). The retry-after lookup `find_map(|(name, value)| (name == "retry-after")...)` is written twice (L472-475 and L533-536).
- **Verification**: http.rs:449-545 has json, request, raw, bytes and send, all over exchange. There are three reply structs (L356-381), and the retry-after find_map is duplicated at L472-475 and L533-536. request and json take no timeout. This is friction, not a defect. The proposed builder reshapes a public API used by many callers, so extracting the retry-after helper is the only small safe step.
- **Impact**: Callers have to choose among five near-identical signatures and three reply shapes. A new per-request option such as timeout has to be threaded through every variant: `request` and `json` still cannot take a timeout.
- **Refactor direction**: Keep one `send(&self, Request) -> Result<BytesReply, HttpFailure>`, built with a small request builder for method, url, headers, body and timeout. Add accessor methods on the reply (`text()`, `json()`, `retry_after()`, `ensure_success()`) in place of the parallel methods and structs, and keep `request` as a thin JSON convenience for its 30+ callers.
- **Severity & priority**: Low · priority 22 · confidence 0.7
- **Status**: partly fixed (reply-type/entry-point merge declined: public API reshaping)

### `design-web-4` — Duplicated logic (DRY): count pluralisation

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): count pluralisation
- **Location**: web/src/features/settings/roles/RolesPane.tsx:49 :: sessionsWord and web/src/features/settings/roles/SharedPartPage.tsx:34 :: sessionsWord; plus inline ternaries e.g. PartEditor.tsx:84-86, PartHistory.tsx:56,238, RolesPane.tsx:206, SharedPartPage.tsx:77,178, MainHome.tsx:32, Shell.tsx:134, TicketHistory.tsx:423
- **Evidence**: sessionsWord is defined byte-identically in two sibling files (`n === 1 ? "1 session" : `${n} sessions``); `rg '=== 1 \? "'` finds 29 hand-written singular/plural ternaries in web/src; PartEditor.tsx:86 re-inlines the same session phrase a third time, and MainHome.tsx:32 / Shell.tsx:134 build the same "N ask(s)" fragment. A `plural(n, one, many)` helper already exists but is private in packages/core/src/prompts/roles.ts:23.
- **Verification**: sessionsWord is byte-identical in RolesPane.tsx:49 and SharedPartPage.tsx:34, and PartEditor.tsx:86 inlines the same phrase a third time. MainHome.tsx:32 and Shell.tsx:134 build the same asks fragment. Most of the other ternaries are grammatically distinct (is/are, it/them, needs/need), so they are not real duplicates. The plural helper in packages/core/src/prompts/roles.ts:23 is private. This is wording drift, which makes it low.
- **Impact**: Wording of the same count drifts between screens (Shell vs MainHome, RolesPane vs SharedPartPage vs PartEditor), and each new count re-derives the rule.
- **Refactor direction**: Export the existing `plural` from packages/core (e.g. @overlord/core/plural) and use it for the identical phrases first: replace both sessionsWord copies and the PartEditor inline phrase, and share one asks fragment between MainHome and Shell.
- **Severity & priority**: Low · priority 22 · confidence 0.7
- **Status**: fixed

### `react-core-2` — RC-18 manual memoisation left with React Compiler on

- **Category**: react-core
- **Pattern**: RC-18 manual memoisation left with React Compiler on
- **Location**: web/vite.config.ts:59 (compiler on); candidates in features/chat/SessionChat.tsx:99,108; features/chat/Transcript.tsx:223,298,310,315; features/chat/useStickToBottom.ts:53-66; features/artifacts/ArtifactPanel.tsx:89,90,107; features/artifacts/ArtifactFrameView.tsx:85,105; features/usage/Usage.tsx:257,336; features/prompts/RoleFinalPrompt.tsx:38,61; features/prompts/SessionPromptTab.tsx:28,32; features/settings/SettingsPage.tsx:141; features/sessions/SummarySplit.tsx:66,87; features/dock/DockProvider.tsx:218-337
- **Evidence**: vite.config.ts:59 runs `babel({ presets: [reactCompilerPreset()] })` with babel-plugin-react-compiler 1.0.0. Outside DataTable.tsx (opted out) and components/ui, web/src still holds 35 `useCallback`, 23 `useMemo` and 13 `memo(` calls (rg counts). Examples that are plain referential-stability wrappers: Transcript.tsx:310-319 `earlier`/`fillMinimap` useCallback around two calls; SessionChat.tsx:99 `send`; Usage.tsx:257 `useMemo(() => accountRows(answer.status), [answer.status])`; RoleFinalPrompt.tsx:61 and SessionPromptTab.tsx:32 the identical `useMemo(() => [...(view?.pieces ?? []), ...(view?.tools ?? [])], [view])` duplicated in two files. DockProvider.tsx holds 6 of the 35 useCallback calls.
- **Verification**: vite.config.ts:59 turns on reactCompilerPreset. The identical `useMemo(() => [...(view?.pieces ?? []), ...(view?.tools ?? [])], [view])` sits at both RoleFinalPrompt.tsx:61 and SessionPromptTab.tsx:32. Many remaining useMemo/useCallback calls only keep references stable, which the compiler already does. This is noise, not a defect, and some wrappers carry identity on purpose (callback refs, subscribe), so each one needs a check before removal.
- **Impact**: Noise: the wrappers look load-bearing and make a reader check dependency lists that the compiler already maintains; a missing dep in one of them is a bug the compiler would have avoided. Not a runtime defect.
- **Refactor direction**: Delete the wrapper and keep the inner function/expression where the value is not passed to a non-compiled consumer. Keep the ones that are semantically load-bearing: lib/media.ts:5 and lib/storage.ts:86 (arguments to useSyncExternalStore / subscribe), Dock.tsx:104 and TodoPanel.tsx:74 and TicketPanel.tsx:266 (callback refs whose identity re-runs attach/detach), DockProvider context-value callbacks, and `memo` on chat rows if the parent list is hand-keyed. Extract the duplicated pieces+tools concatenation into one helper while there.
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: partly fixed

### `react-tooling-1` — Rule 5 (type escape hatches) / rule 4 (unchecked boundary data): double casts on cross-window postMessage frames

- **Category**: react-tooling
- **Pattern**: Rule 5 (type escape hatches) / rule 4 (unchecked boundary data): double casts on cross-window postMessage frames
- **Location**: web/src/features/plugins/kit/bridgeCore.ts: install() lines 144, 153, 158-160, 171; settle() line 63
- **Evidence**: Host frames that cross the window boundary are typed by assertion, not checked. readHost only checks `v === 1` and returns Record<string, unknown>. After that: `frame as unknown as PluginBridgeToFrame & { theme: PluginThemeTokens }` (153), which goes straight into applyTheme (it reads theme.colours and theme.fonts.sans); `message as KitInit` (155); `frame["topics"] as PluginTopic[]` after only Array.isArray, so the elements are never checked (160); `frame as unknown as Extract<PluginBridgeToFrame, {kind: "session-event"}>` (171); `frame["error"] as PluginBridgeError | null | undefined` (63); `win as unknown as { overlordPlugin }` (144). 8 of the 83 `as` casts in web/src are in this one file. The sibling bridge web/src/features/artifacts/kit/bridgeCore.ts reads its frames field by field with typeof checks and has no `as unknown as`.
- **Verification**: I found the casts as described in web/src/features/plugins/kit/bridgeCore.ts. readHost (lines 41-49) checks only source === parent and v === 1. Every frame is then asserted, not checked: `frame as unknown as PluginBridgeToFrame & {theme}` goes straight into applyTheme, which calls Object.entries(theme.colours); `message as KitInit`; `frame["topics"] as PluginTopic[]` after Array.isArray only; the session-event Extract cast; `frame["error"] as PluginBridgeError` in settle (line 64); and the `win as unknown as {overlordPlugin}` cast. Exposure is small because the host is this app, so this stays low.
- **Impact**: If the host sends an init/theme frame without `theme`, or a session-event frame without `session`/`event`, the kit throws a TypeError inside the message listener (Object.entries(undefined)) or hands undefined to plugin callbacks typed as non-null. The compiler cannot catch this drift because each read is asserted. Exposure is limited: the host is this app, and the frame is checked against the parent window and v:1.
- **Refactor direction**: Keep the no-dependency constraint and replace the casts with small hand-written guards per frame kind, for example `function isThemeFrame(f): f is ...` checking `typeof f.theme === 'object' && f.theme !== null && typeof f.theme.fonts === 'object'`, `isSessionEventFrame` checking typeof session === 'string', and topics filtered with a string/shape guard. Ignore frames that fail their guard, as readHost already ignores foreign frames. Type the global with a `declare global { interface Window { overlordPlugin?: OverlordPlugin } }` augmentation in place of the `win as unknown as` cast.
- **Severity & priority**: Low · priority 22 · confidence 0.7
- **Status**: fixed

### `state-orch-1` — Hidden side effects (read-named function that writes)

- **Category**: State management
- **Pattern**: Hidden side effects (read-named function that writes)
- **Location**: crates/overlord/src/merge/train.rs: train_of_slot (lines 1087-1131), train_for_slot (1135-1137)
- **Evidence**: Its siblings train_of_slot_no (1020), train_of_pr, train_of_id, trains_of (1032), open_trains_of (1043), assembling_of (1055) are pure SELECT lookups, but train_of_slot runs `UPDATE merge_train SET state=?1, slot_no=?2, ended_ts=...` (1105-1109) to reopen an ended train or re-point it to a new slot, and otherwise `INSERT INTO merge_train ... 'live'` (1119-1123). Its sole hint is the doc comment ('or a new one (`live`)'). train_for_slot wraps it in db.tx under an equally read-like name. The `<thing>_of` naming convention in this module stands for a lookup everywhere else.
- **Verification**: crates/overlord/src/merge/train.rs:1087-1131 is the only `*_of_*` function in the module that writes: it UPDATEs at 1105-1109 and INSERTs at 1119-1123, while train_of_slot_no (1020), trains_of (1032), open_trains_of (1043) and assembling_of (1055) are pure SELECTs. But its doc comment states that it creates the row, and every caller is already a write path: train.rs:346 registers carried slots, :1485 sets a carried head, :1499 drops a member, and cli/merge.rs:1146 calls train_for_slot. No read-only caller is misled today, so this is naming friction only.
- **Impact**: A caller that reads a slot's train to inspect it (a natural use of a `*_of_*` getter) silently creates a live train row or revives an ended one, changing what open_trains_of and the merge passes see. A reviewer cannot tell from the call site that the merge_train table is mutated.
- **Refactor direction**: Rename to make the write visible, e.g. `ensure_train_of_slot` / `open_or_revive_train` (and `train_for_slot` → `ensure_train_for_slot_tx`), keeping the bodies unchanged. Optionally split into a pure `find_train_of_slot` (the slot-then-PR lookup at 1090-1096) and the write step, so read-only callers use the lookup alone. Use lsp rename so every caller follows.
- **Severity & priority**: Low · priority 22 · confidence 0.6
- **Status**: fixed

### `state-web-3` — localStorage-backed hooks hold per-instance useState copies, inconsistent with the app's shared external stores

- **Category**: State management
- **Pattern**: localStorage-backed hooks hold per-instance useState copies, inconsistent with the app's shared external stores
- **Location**: web/src/lib/storage.ts::useStoredList (38-50), useStoredSizes (56-72), usePersistedFlag (78-97)
- **Evidence**: Each hook reads localStorage once in a useState initializer and writes through on set; there is no subscription and the initializer ignores later `key` changes. The theme, reading and cats settings use useSyncExternalStore over the same localStorage (reading.ts:58-60, cats/store.ts:190-192).
- **Verification**: storage.ts:38-97 hooks read localStorage only in useState initializers with no subscription, unlike useSyncExternalStore-based reading/theme/cats stores; keys are mostly static (details.ts:5, sidebar.tsx:154) but DataTable.tsx:1310/1321 and table/state.ts:49 derive the key from a name, so a key change would keep the stale value.
- **Impact**: Two mounted readers of the same key (or another tab) diverge until remount, and a changed key keeps the previous key's value while writing it under the new key; the app has two conventions for a remembered choice.
- **Refactor direction**: Back these hooks with the same shared stored-store used by reading/theme/cats (useSyncExternalStore keyed on `key`), so every reader of a key sees one snapshot and a key change reads the new value.
- **Severity & priority**: Low · priority 22 · confidence 0.55
- **Status**: fixed

### `web-platform-1` — Intl date formatter rebuilt per call inside a per-message render path (rule 23)

- **Category**: web-platform
- **Pattern**: Intl date formatter rebuilt per call inside a per-message render path (rule 23)
- **Location**: web/src/features/chat/Message.tsx:50-62 (said) and :100; also web/src/features/files/FileBody.tsx:173, web/src/features/inbox/TodoPanel.tsx:50, web/src/features/settings/roles/PartHistory.tsx:92, web/src/features/memory/MemoryPage.tsx:95
- **Evidence**: said() calls when.toLocaleDateString(LOCALE, { day: 'numeric', month: 'short' }) and when.toLocaleString(LOCALE) for every Message, and the sr-only branch at :100 calls new Date(at).toLocaleString(LOCALE) again; Message is rendered once per transcript entry (Transcript.tsx:262, :398). Each toLocale*String call with a locale/options constructs an Intl.DateTimeFormat internally. The same codebase already hoists a module-scope formatter in web/src/features/usage/ForecastPlot.tsx:36 (const weekday = new Intl.DateTimeFormat(LOCALE, { weekday: 'short' })), so the two conventions coexist.
- **Verification**: Confirmed: web/src/features/chat/Message.tsx:58-59 call toLocaleDateString/toLocaleString(LOCALE, …) on each said() call, and :100 calls toLocaleString again. The same per-call pattern appears in FileBody.tsx:173, TodoPanel.tsx:50, PartHistory.tsx:92, MemoryPage.tsx:95 and PasskeysSection.tsx:36, while ForecastPlot.tsx:36 hoists a module-scope Intl.DateTimeFormat. So two conventions do coexist. The cost is a minor per-render allocation, which is low severity.
- **Impact**: A formatter construction per message per render in the longest list of the app (the chat transcript re-renders while a turn streams); avoidable main-thread work, and two date-formatting conventions for maintainers to follow.
- **Refactor direction**: Create the formatters once at module scope next to LOCALE (e.g. const dayFmt = new Intl.DateTimeFormat(LOCALE, { day: 'numeric', month: 'short' }); const fullFmt = new Intl.DateTimeFormat(LOCALE, { dateStyle: 'medium', timeStyle: 'medium' })) and call dayFmt.format(when) / fullFmt.format(when), as ForecastPlot.tsx already does; apply the same to the other listed call sites. Output is unchanged when the options match.
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: fixed

### `complex-orch-5` — Very long, high-branching function with many params

- **Category**: Appropriate complexity
- **Pattern**: Very long, high-branching function with many params
- **Location**: crates/overlord/src/swarm/waiting_on.rs: fn merge_fact (line 467-664)
- **Evidence**: ~197 lines, 6 parameters, branch count ~85 (includes match arms), depth ~5; builds a user-facing WaitingOn per merge-slot state.
- **Verification**: crates/overlord/src/swarm/waiting_on.rs:467-664 `merge_fact` is about 200 lines with 6 parameters and CC above 15, but it is a flat ladder of early returns: train landed, carried, auto-merge held, Called, Expired, then review state. Most of the lines are user-facing format! text. The claimed 85 branches and the high severity are overstated: it carries no runtime risk, and the first-match-wins order is easiest to read in one place. Medium at most, with low leverage.
- **Impact**: Every new slot state or wording adds a branch to one function; db/key/now parameters travel through all helpers.
- **Refactor direction**: One helper per slot state (landed, called, ready, waiting) returning WaitingOn; bundle (db,key,now,tickets,live) into a `WaitCtx` shared with `one` (same shape, 7 params).
- **Severity & priority**: Medium · priority 20 · confidence 0.6
- **Status**: fixed

### `complex-orch-8` — Long function, deep nesting

- **Category**: Appropriate complexity
- **Pattern**: Long function, deep nesting
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: fn launch (line 174-381)
- **Evidence**: ~207 lines, CC ~57, depth ~5; spawn setup, env building and error handling in one body.
- **Verification**: crates/overlord/src/rpc/supervisor/child.rs:174-381 `launch` is about 207 lines in one body that holds the state lock throughout. It resets the spec, handles nap state, applies the access overlay (lines ~235-250), falls back for the resume path and cwd, prepares omp, then spawns. This is long and medium, not high: no crash path was shown. It is the session-spawn and access-overlay code, so it sits in a deferred area. deferred: sec-session-isolation.
- **Impact**: Hard to test process-spawn preparation separately from spawning.
- **Refactor direction**: Extract command/env building and post-spawn registration into helpers.
- **Severity & priority**: Medium · priority 20 · confidence 0.7
- **Status**: deferred: sec-session-isolation (rpc/supervisor)

### `arch-orch-8` — Misplaced ownership: session-store reads (orchestrator identity) implemented in the merge module

- **Category**: Architecture coherence
- **Pattern**: Misplaced ownership: session-store reads (orchestrator identity) implemented in the merge module
- **Location**: crates/overlord/src/merge/slots.rs is_orchestrator:42, profile_name:598, orchestrator_name:611, require_orchestrator:628
- **Evidence**: `orchestrator_name` (merge/slots.rs:611) and `profile_name` (:598) run their own `SELECT ... FROM sessions` queries inside merge/slots.rs, even though `store::sessions` (already imported here for `read_session`/`main_name`) owns that table. `is_orchestrator` (:42) parses with `Profile::parse(profile) == Some(Profile::Orchestrator)`, so the typing is correct; the issue is where the lookup lives. Callers outside the slot code get a session fact through merge: cli/merge.rs (:860, :946, :967, :1171, :1325, :1417), merge/pass.rs:187, merge/callable.rs:199, merge/land.rs:559.
- **Verification**: slots.rs:598-638 queries `sessions` directly, while store/sessions.rs (read_session :353, main_name :449) owns that table. But store/sessions.rs has no single live-session filter to reuse: `retired_ts IS NULL` is repeated at :272, :296, :477 and :868, none combined with gone_ts, and reviewer/pool.rs:244 and requests.rs:186 query sessions directly too. So the 'written twice' framing is inaccurate. Moving orchestrator_name/profile_name into store/sessions is a small, safe ownership fix; callers are cli/merge.rs, merge/{callable:199, land:559, pass:187}.
- **Impact**: A change to how sessions are stored or retired (the `retired_ts`/`gone_ts` filter in orchestrator_name) has to be made in merge/slots.rs as well as in store/sessions.rs. The 'live session' rule is written twice, and the two copies can diverge.
- **Refactor direction**: Move `orchestrator_name` and `profile_name` into store/sessions.rs, reusing its live-session filter, and have merge::slots and the CLI call them from there.
- **Severity & priority**: Low · priority 20 · confidence 0.5
- **Status**: fixed

### `arch-rustlib-6` — Test doubles shipped in the production library while a test-kit crate exists

- **Category**: Architecture coherence
- **Pattern**: Test doubles shipped in the production library while a test-kit crate exists
- **Location**: crates/overlord-core/src/exec.rs FakeExec (line 686), crates/overlord-core/src/clock.rs FakeClock (98-150), crates/overlord-core/src/lib.rs re-exports (FakeClock, FakeExec)
- **Evidence**: FakeExec ('Answers from a script ... so a test can prove what ran') and FakeClock are pub, unconditionally compiled and re-exported at the crate root (`pub use clock::{Clock, FakeClock, FixedClock, ...}`, `pub use exec::{Exec, FakeExec, RealExec}`); every use of FakeExec in crates/overlord/src is inside #[cfg(test)] modules (e.g. client.rs:364, doctor/fix.rs:428). crates/overlord-testkit exists precisely for 'what overlord's unit tests share'.
- **Verification**: FakeExec (exec.rs:686) and FakeClock (clock.rs:98) are pub, compiled without any cfg, and re-exported at lib.rs root. Every FakeExec::new/FakeClock::new hit in crates/overlord/src sits in test modules (client.rs:364+, doctor/fix.rs:428+, etc.), and overlord-testkit and overlord-db never use them. overlord-db's `unsynced` feature shows the feature-gate pattern is available. The linker discards the unused code, so the cost is API surface only.
- **Impact**: Test scaffolding is part of the production API of the base crate and compiled into every shipped binary, and there are two homes for shared test helpers, so new fakes have no clear place.
- **Refactor direction**: Gate FakeExec/FakeClock behind a `testing` feature of overlord-core enabled only from dev-dependencies (as overlord-db already does with its `unsynced` feature), or move them to overlord-testkit if the trait objects allow; behaviour of tests unchanged.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: partly fixed (FakeExec deferred: sec-guard-gaps + sec-session-isolation, exec.rs off-limits)

### `arch-web-6` — File-level circular import

- **Category**: Architecture coherence
- **Pattern**: File-level circular import
- **Location**: web/src/features/settings/SectionPane.tsx:27; web/src/features/settings/roles/RolesPane.tsx:30
- **Evidence**: SectionPane imports RolesPane (and type Reveal) from ./roles/RolesPane; RolesPane imports PartList from ../SectionPane.
- **Verification**: SectionPane.tsx:27 imports RolesPane and Reveal from ./roles/RolesPane, and roles/RolesPane.tsx:30 imports PartList from ../SectionPane: a real file cycle. Both sides are function components, so there is no runtime evaluation hazard. Extracting PartList also requires updating its importers SettingsPage.tsx:41 and ScheduleRow.test.tsx:7.
- **Impact**: Module evaluation order depends on which file loads first; the parent pane and the child pane cannot be read or tested in isolation.
- **Refactor direction**: Move PartList into its own file (features/settings/PartList.tsx) imported by both.
- **Severity & priority**: Low · priority 20 · confidence 0.9
- **Status**: fixed

### `clarity-daemon-2` — Inconsistent terminology: ticket vs subject (and worker vs session)

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: ticket vs subject (and worker vs session)
- **Location**: crates/overlord/src/store/tickets.rs:2, 161-171 (no_subject), 355, 509; store/sessions.rs:811; supervisor/stagnation.rs:626
- **Evidence**: The module is `tickets`, its type is TicketRecord, and its messages say "{slug} is closed: a closed ticket never reopens" (171, 509, 523), but the same file's errors say "no subject {} in workspace {}" (163) and "subject {} already exists in workspace {}" (355); the table is `subjects`, a neighbour table is `subject_notes` (store/tickets.rs:576, supervisor/stagnation.rs:626), the CLI verbs are `subject show/close`. Only the module header (line 2) explains 'ticket (TS "subject")'. store/sessions.rs:811 also says 'Retire a worker' for what the rest of the code calls a session.
- **Verification**: The two names are mixed as claimed. store/tickets.rs:163 says "no subject … in workspace" and :355 says "subject … already exists", but :171 and :509 say "a closed ticket never reopens". store/sessions.rs:811 says "Retire a worker". This is naming inconsistency (low by the rubric), and the module header (line 2) documents the TS "subject" legacy on purpose. The wording is shown to users and pinned by tests: tests/tickets.rs:127,203, subject_cli.rs:150, pins.rs:564, workspace_verbs.rs:410, plus swarm/dispatch.rs:100.
- **Impact**: Two names for one entity in user-visible error text and SQL; a reader or agent grepping 'ticket' misses subject code and vice versa. Error messages shown to operators mix the two words.
- **Refactor direction**: Pick the user-facing word (ticket), use it in all messages and docs, and keep `subjects` only as the legacy table/verb name documented once in a glossary comment at the table constants; align 'worker' wording to 'session'.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: declined: behaviour change (the ticket/subject wording is user-visible and pinned by tests)

### `clarity-orch-3` — Misleading name: query function whose flag turns on writes

- **Category**: Code clarity
- **Pattern**: Misleading name: query function whose flag turns on writes
- **Location**: crates/overlord/src/swarm/alerts.rs:616-635 (current_alerts)
- **Evidence**: `current_alerts(s, key, now, record: bool)` reads like a pure query, but with `record == true` it calls record_pane_read (a DB write) for every session instead of pane_gone. The only true caller is workspace_pass (alerts.rs:806); the API readers (api/routes/panel.rs:1470, api/routes/reads.rs:83) pass `false`.
- **Verification**: current_alerts (alerts.rs:616-635) calls record_pane_read, a write, when `record` is true; only workspace_pass (alerts.rs:806) passes true, and api/routes/panel.rs:1470 and reads.rs:83 pass false. The doc comment at alerts.rs:613-614 does document the side effect, which weakens the finding to a bare-bool call-site readability issue. An enum parameter is a safe change, but the two api/ callers are deferred: sec-api-trust.
- **Impact**: A caller copying the alert pass's call gets DB writes from what its name presents as a read; at call sites the bare `true`/`false` gives no hint of the side effect.
- **Refactor direction**: Split into `current_alerts` (read-only) and `record_and_current_alerts`/`alert_pass_read` for the pass, or replace the bool with an enum `PaneRead { Record, ReadOnly }` so the write is named at the call site.
- **Severity & priority**: Low · priority 20 · confidence 0.6
- **Status**: fixed (API callers untouched)

### `complex-daemon-7` — Long function, linear stages with early exits

- **Category**: Appropriate complexity
- **Pattern**: Long function, linear stages with early exits
- **Location**: crates/overlord/src/sweeper/pass.rs: pub async fn sweeper_pass (l.101-222)
- **Evidence**: ~122 lines, ~16 decision points; reads settings, aborts overrun runs, flushes, selects due notes, defines two closures (with_told, finish) that capture state, then notifies and marks checked; four separate `Run {..}` literals with 5 fields each.
- **Verification**: sweeper/pass.rs:101-222 `sweeper_pass` is a linear sequence with early exits. It has two capturing closures (`with_told`, `finish`) and three explicit `Run { .. }` literals (aborted at 135, error at 192, sent at 211) beside the existing `skip` helper. It is readable and mostly linear, so this is only minor friction.
- **Impact**: Closures capturing `told`/`d` make flow hard to follow; the abort branch and send branch cannot be tested without the full PassDeps.
- **Refactor direction**: Extract `abort_if_overrun(d, session) -> Option<Run>`, `due_notes(d, recheck) -> (usize, Vec<PinView>)` and Run constructors (Run::aborted, Run::failed).
- **Severity & priority**: Low · priority 20 · confidence 0.5
- **Status**: fixed

### `complex-orch-15` — Long function

- **Category**: Appropriate complexity
- **Pattern**: Long function
- **Location**: crates/overlord/src/merge/attach.rs: fn attach_pr (line 267-431); crates/overlord/src/merge/land.rs: fn land (line 772-882, 6 params, tuple of 7 destructured from one block)
- **Evidence**: attach_pr 164 lines/5 params; land 110 lines, 6 params, and a 7-tuple `(t, pr, account, ignored, covered, updated_this_call, adopted_ago)` returned from a block.
- **Verification**: `land` (crates/overlord/src/merge/land.rs:772-882) does destructure a 7-tuple out of a block at ~781. It already separates reading from acting, though, through the pure `decide(&LandFacts{..})`, so a `LandInputs` struct would only name the tuple. `attach_pr` (attach.rs:267-431) is long, but it takes an `AttachCtx` with 5 params and is a linear validate-then-record sequence.
- **Impact**: The 7-tuple is a data clump that should be a named struct; long bodies mix reading and acting.
- **Refactor direction**: Replace tuple with a `LandInputs` struct built by a loader fn; split attach_pr into resolve/verify/store.
- **Severity & priority**: Low · priority 20 · confidence 0.6
- **Status**: fixed (land only)

### `complex-web-8` — Long function

- **Category**: Appropriate complexity
- **Pattern**: Long function
- **Location**: web/src/features/memory/MemoryPage.tsx:222-463 MemoryPage
- **Evidence**: ~241-line component; a DOM-measuring useEffect (querySelectorAll '[aria-pressed="true"]', getBoundingClientRect, magic 48px) and several callbacks (clearFilters etc.) live in the component beside ~13 ternaries; 6 props, already delegating state to useMemoryPage.
- **Verification**: MemoryPage (MemoryPage.tsx:222-~460) is long, but almost all of it is JSX. State already lives in useMemoryPage and the list in MemoryList. The DOM-measuring chip effect (lines ~247-260) is about 14 lines. This is a single-page composition, not two unrelated concerns and not CC>15, so it is low. A FilterChips extraction is a valid tidy-up.
- **Impact**: Chip-row scrolling, focus and rendering of filters/list/empty states in one body.
- **Refactor direction**: Extract a FilterChips component owning the chips ref, scroll-into-view effect and clearFilters focus; keep MemoryPage as composition.
- **Severity & priority**: Low · priority 20 · confidence 0.5
- **Status**: fixed

### `complex-web-9` — High parameter count

- **Category**: Appropriate complexity
- **Pattern**: High parameter count
- **Location**: web/src/features/inbox/InboxPage.tsx:83-301 InboxPage
- **Evidence**: 15 destructured props (snapshot,rows,total,counts,paging,error,project,open,hrefOf,now,view,onView,shown,hrefOfTodo,show) on a ~218-line component with ~17 ternaries.
- **Verification**: The 15 destructured props at InboxPage.tsx:83-98 are confirmed. Each one is documented, and the component is used by one route (routes/_authed/inbox.tsx:65) plus tests and stories. The wide interface is friction, not measurable duplication, so it is low. Grouping the props is behaviour-preserving but also changes the tests and stories.
- **Impact**: Callers pass long prop lists; related props (open/hrefOf/hrefOfTodo, view/onView, paging/total/counts) always travel together.
- **Refactor direction**: Group into objects: `links:{open,hrefOf,hrefOfTodo}`, `view:{value,onChange}`, `list:{rows,total,counts,paging}`.
- **Severity & priority**: Low · priority 20 · confidence 0.6
- **Status**: fixed

### `dead-daemon-6` — Unreferenced builder method / configuration never applied

- **Category**: Dead code
- **Pattern**: Unreferenced builder method / configuration never applied
- **Location**: crates/overlord/src/mesh.rs: Mesh::with_timeouts (l.359-363), Timeouts (l.49-60)
- **Evidence**: rg -w with_timeouts crates/ returns only the definition. Timeouts is used only at mesh.rs:352 (Timeouts::default()) and in the with_timeouts signature, so the pub Timeouts struct can never hold anything but its defaults.
- **Verification**: mesh.rs:360 defines with_timeouts, and no caller exists. Timeouts (l.49-60) is only ever built through Timeouts::default() at l.352, so the public tuning knob is never used.
- **Impact**: The public builder suggests the mesh timeouts are tunable, but nothing tunes them, not even a test.
- **Refactor direction**: Delete with_timeouts. Then either turn the Timeouts defaults into consts or make Timeouts private to mesh.rs.
- **Severity & priority**: Low · priority 20 · confidence 0.9
- **Status**: deferred: sec-session-isolation + sec-api-trust (mesh.rs)

### `dead-orch-8` — Pub function reached only from tests (and the module doc claims a use)

- **Category**: Dead code
- **Pattern**: Pub function reached only from tests (and the module doc claims a use)
- **Location**: crates/overlord/src/swarm/rules.rs:191 `replace_rule` (and `rule_spans` :41, whose only production caller is `replace_rule`)
- **Evidence**: `replace_rule` is called only in the rules.rs test module (:344). `rule_spans` has one production call site, inside `replace_rule` (:192); its other users are the test modules in rules.rs and rule_store.rs:322. The module doc (rules.rs:1-2) lists 'the one rule an amendment replaces' as a responsibility, but rule_store's amendments never call `replace_rule`.
- **Verification**: `replace_rule` (rules.rs:191) has no production caller. The finding misses one test caller, tests/rule_cli.rs:261, which uses it as a helper to make a file stale; that caller is still test-only. The module doc's line about 'the one rule an amendment replaces' (rules.rs:1-2) is stale, and `rule_spans`/`Repeats::Refused` are reached in production only through `replace_rule`. Note that crates/overlord-db/src/migrations.rs:3696 mentions `rule_spans` in a historical comment, so keep or edit that reference if the function is renamed or gated.
- **Impact**: The doc describes a code path that does not run in production, and two pub functions plus the `Repeats::Refused` branch are kept alive only by tests.
- **Refactor direction**: Gate `replace_rule` (and `rule_spans`, if nothing else needs it) with #[cfg(test)], or delete them and their tests, and remove the amendment line from the module doc.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: fixed

### `dead-rustlib-7` — Unreferenced export reachable only from its own tests

- **Category**: Dead code
- **Pattern**: Unreferenced export reachable only from its own tests
- **Location**: crates/overlord-core/src/ids.rs: pad_id (lines 64-68) and ID_SLOT (line 13)
- **Evidence**: `rg -w pad_id crates` matches only the definition and the inline tests (ids.rs:92, 152-153). ID_SLOT (pub(crate)) is read only by pad_id and by a test asserting `ID_SLOT == 3` (ids.rs:154). Nothing outside the file pads ids with it.
- **Verification**: ids.rs:65 `pad_id` and ids.rs:13 `ID_SLOT` are used only by each other and by the inline tests (ids.rs:92, 152-154). Nothing else in the repo calls them.
- **Impact**: A layout constant and a padding helper describe a column width ('the cells an id takes in a line or a panel row') that no renderer uses, which misleads anyone changing id display.
- **Refactor direction**: Delete pad_id, ID_SLOT and their two test assertions.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: fixed

### `design-orch-6` — Duplicated logic (DRY): poison-tolerant db `lock` helper redefined per module

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): poison-tolerant db `lock` helper redefined per module
- **Location**: crates/overlord/src/cli/merge.rs lock (L54-56), cli/config.rs (L34), cli/subject.rs (L35), cli/upgrade.rs (L87), merge/attach.rs (L31), merge/slots.rs (L2630), swarm/start.rs (L28)
- **Evidence**: `fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> { db.lock().unwrap_or_else(PoisonError::into_inner) }` is defined 19 times across the crate, 7 of them in this slice. There are about 200 inline `unwrap_or_else(PoisonError::into_inner)` calls besides. `Swarm::db()` (swarm/mod.rs L148) and `cli::mod` (L301) already wrap the same policy.
- **Verification**: grep finds 19 identical `fn lock(db: &Mutex<Db>)` helpers using `unwrap_or_else(PoisonError::into_inner)`, for example cli/merge.rs:54, merge/attach.rs:31, merge/slots.rs:2630 and swarm/start.rs:28. Each is a 3-line helper, and the repo prefers locality, so this is minor friction. A shared lock_db is a safe mechanical replacement.
- **Impact**: The rule "a poisoned db mutex is recovered, not propagated" is spread over many copies. Changing it (e.g. to log the poisoning) means hunting every copy, and a new module can easily take a different stance.
- **Refactor direction**: Add one `pub fn lock_db(db: &Mutex<Db>) -> MutexGuard<'_, Db>` (e.g. in overlord-db or a crate-level util) and replace the per-module `lock` copies with imports.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: partly fixed (rest deferred: see list)

### `design-web-5` — Duplicated logic (DRY): no-image Markdown component

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): no-image Markdown component
- **Location**: web/src/features/sessions/NowLine.tsx:14, web/src/features/sessions/TicketHistory.tsx:63, web/src/features/reading/ReadingSection.tsx:104 :: NoImage
- **Evidence**: Three identical `function NoImage() { return null; }` components (two in the same sessions feature with the same comment) passed to Markdown to suppress pictures.
- **Verification**: components/Markdown.tsx:37 already exports `NoImage: MarkdownImage = () => null`. NowLine.tsx:14, TicketHistory.tsx:63 and ReadingSection.tsx:104 each define their own identical local NoImage instead of importing it. The fix is to import the existing export and delete the three copies.
- **Impact**: Minor: the same 'Markdown without images' intent is restated per caller instead of being a Markdown option.
- **Refactor direction**: Export one `NoImage` (or a `images={false}` prop) from components/Markdown.tsx and use it in the three callers.
- **Severity & priority**: Low · priority 20 · confidence 0.9
- **Status**: fixed

### `react-arch-2` — Rule 3: a resource that has a query-options factory is read with a raw SDK call that bypasses the cache

- **Category**: react-architecture
- **Pattern**: Rule 3: a resource that has a query-options factory is read with a raw SDK call that bypasses the cache
- **Location**: web/src/pwa.ts:179 (getApiUpgrade direct call; import at line 6)
- **Evidence**: `const status = (await getApiUpgrade({ throwOnError: true })).data;` calls the generated SDK directly. The same endpoint has a single factory, `upgradeQuery` (packages/api/src/upgrade/query.ts:10, keyed by the generated `getApiUpgradeQueryKey`). The upgrade view (packages/core/src/shell/footer.ts:52) and TicketCard (web/src/features/chat/TicketCard.tsx:230) read that factory, and the change stream and upgrade writes invalidate it (packages/api/src/shell/changes.ts:83, upgrade/writes.ts:30,60). pwa.ts is the only reader in web/src or packages that goes around it.
- **Verification**: web/src/pwa.ts:6,179 call the generated getApiUpgrade directly. It is the only non-factory reader: footer.ts:52, TicketCard.tsx:230, changes.ts:83 and upgrade/writes.ts:30,60 all go through upgradeQuery (packages/api/src/upgrade/query.ts:10). The impact is minor: one call site, inside a try/catch, used once for a reload decision. The fix needs the client, which is a non-exported local const in web/src/main.tsx:30 (also passed to configureApi:35), so main.tsx would have to pass it to pwa.ts or export it. Small and behaviour-preserving apart from cache population.
- **Impact**: The result pwa.ts reads is never written to the `upgradeQuery` cache entry, so the footer and TicketCard can show an older upgrade status than the one the service-worker reload logic just acted on, and the same GET is sent twice. Low: a single call site.
- **Refactor direction**: Read it through the cache with `queryClient.fetchQuery(upgradeQuery)`; pass `{ ...upgradeQuery, staleTime: 0 }` if it must be fresh, as packages/api/src/setup/writes.ts:30 already does for workspacesQuery. Every reader then shares one key and the cache stays current. Drop the direct `sdk.gen` import from pwa.ts.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: fixed

### `state-daemon-2` — Mutable global read through a no-parameter function

- **Category**: State management
- **Pattern**: Mutable global read through a no-parameter function
- **Location**: crates/overlord/src/omp.rs :: READY, ready(), refresh_readiness() (lines 224-247)
- **Evidence**: `static READY: LazyLock<Mutex<Result<(), String>>>` is written by `refresh_readiness`, which daemon/mod.rs:600-606 calls once at start and then every READINESS_EVERY on a spawned loop. It is read by `ready()`, a no-parameter function that api/mod.rs:363 wires as the `/healthz` seam (`HealthCheck(Arc::new(crate::omp::ready))`). The API already has an injectable `HealthCheck` seam, yet the daemon's real value lives in a process global initialised to `Err("omp not checked yet")`.
- **Verification**: `static READY` (omp.rs:225) is written by `refresh_readiness`, which daemon/mod.rs:600 and :606 call, and read by the no-argument `ready()` that api/mod.rs:363 installs as the `HealthCheck` seam. The global does sidestep an existing injectable seam. The impact is small: one daemon per process in production, and the static is documented. The fix requires changing the seam wiring in api/mod.rs (deferred: sec-api-trust).
- **Impact**: `/healthz`'s answer depends on hidden process state, not on anything passed to the API. A second daemon instance in one process (tests that run overlordd in-process) shares and overwrites the same readiness value. The writer and the reader are coupled only through the static.
- **Refactor direction**: Have the daemon own an `Arc<Mutex<Result<(), String>>>` (or a small `Readiness` struct) created at start. `refresh_readiness` writes it and returns the new value, and the `HealthCheck` closure built in api/mod.rs captures a clone of it. Remove the static.
- **Severity & priority**: Low · priority 20 · confidence 0.65
- **Status**: deferred: sec-session-isolation (omp.rs)

### `complex-orch-9` — Deeply nested frame dispatcher with 6 params

- **Category**: Appropriate complexity
- **Pattern**: Deeply nested frame dispatcher with 6 params
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: fn on_frame (line 773-892)
- **Evidence**: ~119 lines, 6 params, depth ~7, CC ~30; branches on frame `type` string.
- **Verification**: crates/overlord/src/rpc/supervisor/child.rs:773-892 `on_frame` takes self plus 5 arguments, about 120 lines, and matches on the stringly-typed `type` field inside the state-lock block, with tool-call tracking mixed in before the dispatch. The match arms are short, and the default arm relays unknown frames, so a typed enum would need a catch-all variant to keep that behaviour. CC is about 20: medium, with modest leverage.
- **Impact**: Protocol dispatch with nested matching; each frame kind not individually testable.
- **Refactor direction**: Parse the frame into a typed enum first, then one handler method per variant.
- **Severity & priority**: Medium · priority 18 · confidence 0.55
- **Status**: deferred: sec-session-isolation (rpc/supervisor)

### `arch-web-11` — Bidirectional feature coupling chat<->artifacts

- **Category**: Architecture coherence
- **Pattern**: Bidirectional feature coupling chat<->artifacts
- **Location**: web/src/features/artifacts/ArtifactCite.tsx:6-7; web/src/features/artifacts/ArtifactPanel.tsx:22; web/src/features/chat/Cited.tsx:18
- **Evidence**: artifacts imports CLIP/clamp/FIELD_ROOM/FIELD_WIDTH from chat/CiteSelection, CommentField from chat/CommentField and focusComposer/focusSend from chat/composerFocus; chat/Cited.tsx imports useArtifactOpener from artifacts/opener.
- **Verification**: The chat and artifacts features import each other. artifacts/ArtifactCite.tsx:6-7 imports CLIP/clamp/FIELD_ROOM/FIELD_WIDTH and CommentField from chat, and chat/Cited.tsx:18 imports useArtifactOpener from artifacts/opener. The composerFocus import in ArtifactPanel.tsx:22 is a legitimate cross-feature call, so extracting only the cite-field geometry and CommentField is enough to remove the mutual dependency.
- **Impact**: Citation-field geometry and the comment field are chat internals reused by artifacts, so a change to chat's cite UI breaks the artifact panel and vice versa.
- **Refactor direction**: Extract the cite-field pieces (CiteSelection constants, CommentField) to a shared features/cite/ (or components/) module imported by both chat and artifacts.
- **Severity & priority**: Low · priority 18 · confidence 0.7
- **Status**: deferred: sec-api-trust (web/src/features/chat/**)

### `clarity-daemon-6` — Cryptic names: Row columns prefixed `m_` and single-letter bindings for domain values

- **Category**: Code clarity
- **Pattern**: Cryptic names: Row columns prefixed `m_` and single-letter bindings for domain values
- **Location**: crates/overlord/src/supervisor/tickets.rs:285-288 (Row.m_state, m_note, m_slot_no), 359-540 (params r, g, d), 591-595 (positional r.get(9)/get(17)); store/tickets.rs (let r = record_of/open_record at 224, 266, 397, 419, 464, 506, 556, 603); prompts/store.rs (let d = def(id)? at 109, 147, 235, 266, 290; let s = stored(..) 148)
- **Evidence**: `m_state`/`m_note`/`m_slot_no` abbreviate 'merge slot' without saying so (the doc comment only appears on m_slot_no), and Row is filled by column ordinal (`m_state: r.get(9)?` ... `m_slot_no: r.get(17)?`) from a 70-line SQL string. Functions in tickets.rs take `r: &Row, d: &Derived, g: &Reading` where `g` is the thresholds+live-state context (not a mnemonic for 'Reading'); prompts/store.rs binds `d` for a PromptDef and `s` for the stored row in the same function; store/tickets.rs binds `r` to a TicketRecord eight times. session_files binds fields(e) to `m` in entry.rs:289/462 and tools.rs:65 but `f` in entry.rs:186/213 and tools.rs:126 for the same call.
- **Verification**: In supervisor/tickets.rs, Row has m_state, m_note and m_slot_no (284-287), filled by ordinal from a long SQL SELECT (r.get(9), r.get(10), r.get(17) near 589-595). Helper parameters are named r, d and g (g: &Reading, struct at 318). prompts/store.rs binds `let d = def(id)?` five times (109-290) and `let s = stored(...)` at 148. Reading columns by position is the usual rusqlite style, so this is comprehension friction only.
- **Impact**: Slows comprehension of the supervisor's due logic, and positional column indices make reordering the SELECT a silent bug.
- **Refactor direction**: Rename to merge_state/merge_note/merge_slot_no, `g`->`reading`/`ctx`, `d`->`def`, `r`->`record`; one binding name for session_files::fields; read the supervisor columns by name or index constants.
- **Severity & priority**: Low · priority 18 · confidence 0.7
- **Status**: fixed (store/tickets.rs and prompts/store.rs parts)

### `clarity-orch-5` — Magic numbers: positional column indices

- **Category**: Code clarity
- **Pattern**: Magic numbers: positional column indices
- **Location**: crates/overlord/src/merge/slots.rs:228-283 (COLUMNS, slot_row)
- **Evidence**: slot_row reads 23 columns by index (r.get(0)..r.get(22), plus 8/9/10/12 reused in error constructors) that must match the order of the COLUMNS string literal at line 228. Named access (`row.get("name")`) is already used elsewhere in the workspace (overlord-db/src/state/facts.rs, rpc/supervisor/mod.rs).
- **Verification**: slot_row (slots.rs:240-283) reads indices 0-22 positionally, and they must match the COLUMNS literal at slots.rs:228-230; indices 8 and 10 are repeated in the error constructors. The coupling is local, with the two sitting 10 lines apart, so it is low. Reading the columns by name is a safe change.
- **Impact**: Inserting a column in COLUMNS shifts every later index silently; the numbers carry no meaning when read.
- **Refactor direction**: Read columns by name (`r.get("phase_ts")?`) in slot_row, as other modules do; same for train.rs row mapping (train.rs:987-988).
- **Severity & priority**: Low · priority 18 · confidence 0.6
- **Status**: fixed

### `clarity-rustlib-3` — Misleading names: comments that define items by pointing to removed TypeScript sources and planning documents

- **Category**: Code clarity
- **Pattern**: Misleading names: comments that define items by pointing to removed TypeScript sources and planning documents
- **Location**: crates/overlord-core/src/exec.rs:2,21,24,82,230; crates/overlord-core/src/lib.rs:1; crates/overlord-core/src/processes/mod.rs:1; crates/overlord-db/src/state/mod.rs:1-3; crates/overlord-db/src/state/kinds.rs:61,257; crates/overlord-core/src/jobs.rs:20
- **Evidence**: Item docs explain Rust items only by their TS ancestor, and that ancestor is no longer in the repository (no root src/; the only run.ts files are scripts/*-eval/run.ts). Examples: `/// RUN_TIMEOUT_MS: the timeout of a call that names none.` (exec.rs:21), `/// One command to run, with run.ts's options.` (exec.rs:82), `/// The TS AbortSignal` (exec.rs:24), `//! The ports of src/core` (lib.rs:1), `//! src/state/**: ... The subject entity, ticket.removed and ticket_view_shadow are gone (the plan's Decision 15)` (overlord-db state/mod.rs:1-3), `/// Its name in TS's JOB_NAMES` (jobs.rs:20). Across the non-test code of the slice there are about 68 mentions of TS/Bun/the plan.
- **Verification**: The cited docs are as described. exec.rs:2 ('run.ts's Run type'), exec.rs:21 ('RUN_TIMEOUT_MS: ...'), exec.rs:24 ('The TS AbortSignal'), exec.rs:82 ('run.ts's options'), lib.rs:1 ('The ports of src/core'), overlord-db/src/state/mod.rs:1-3 ('the plan's Decision 15', 'gone') and jobs.rs:20 ('TS's JOB_NAMES') all point to sources or plans that are not in the repository (src/**/*.ts is absent). Some TS mentions are justified, for example spawn_error's Bun wording at exec.rs:316, which explains why the messages read as they do. The fix has to be selective, but it is a comment-only change and safe.
- **Impact**: A maintainer (an agent, per the repo conventions) can't follow these references. The comments describe history and things that were removed instead of what the item does now, so they slow understanding and add no meaning. This is separate from the justified TS references that record wire or format compatibility (json.rs, compare.rs, pyfloat.rs), which should stay.
- **Refactor direction**: Rewrite each listed doc so it states the item's present contract (for example: `/// The timeout of a call that names none.`, `//! The fact log, its fold and the projector for the upgrade entity.`). Drop the 'gone' and 'Decision 15' history. Keep TS mentions only where they pin an output format that has to stay byte-compatible.
- **Severity & priority**: Low · priority 18 · confidence 0.7
- **Status**: partly fixed: every stale doc outside exec.rs; exec.rs deferred: sec-guard-gaps + sec-session-isolation

### `clarity-web-3` — Cryptic names (single-letter component props for domain objects)

- **Category**: Code clarity
- **Pattern**: Cryptic names (single-letter component props for domain objects)
- **Location**: web/src/features/inbox/TodoPanel.tsx:62 (r: TodoRow); web/src/features/sessions/TicketPanel.tsx:241 (r: SubjectRow); web/src/features/inbox/followups.tsx:130,196,208,255,278,301,542,660 (f: Followup); web/src/features/memory/MemoryPage.tsx:238,473 (m: MemoryPageModel); web/src/features/setup/ModelPart.tsx:187 (c: Check)
- **Evidence**: These are component props and page-wide locals, not loop or cell-callback variables. `f` is the Followup prop of 8 components in followups.tsx, with 55 `f.` reads. `m` is the whole memory page model, with 40 `m.` reads in MemoryPage.tsx and passed on as the prop `m`. `r` is the row prop of the two dock panels. Sibling components use full words for the same role (`count`, `ask`, `grant`, `row`).
- **Verification**: Confirmed single-letter domain props: `f: Followup` on many components in followups.tsx (130, 196, 208, 255, 278, 301, 542, 660), `m: MemoryPageModel` at MemoryPage.tsx:473, `r: TodoRow` at TodoPanel.tsx:62, `r: SubjectRow` at TicketPanel.tsx:241 and `c: Check` at ModelPart.tsx:187. This is purely naming friction; LSP renames fix it without changing behaviour.
- **Impact**: In long components (followups.tsx 729 LOC, MemoryPage.tsx 572 LOC) a reader has to jump back to the signature to learn what `f.`, `m.` or `r.` hold. The props also break the codebase's own 'explicit names' convention, which agents rely on to search.
- **Refactor direction**: Rename the props to `followup`, `row` (or `todoRow`/`taskRow`), `model` and `check`. These are mechanical renames, done with the LSP.
- **Severity & priority**: Low · priority 18 · confidence 0.7
- **Status**: fixed

### `complex-daemon-13` — High cyclomatic complexity

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity
- **Location**: crates/overlord/src/pins.rs: fn inferred (l.834-914); crates/overlord/src/reviewer/requests.rs: pub fn assign (l.745-826); crates/overlord/src/ci_main/pass.rs: pub async fn ci_main (l.467-560)
- **Evidence**: inferred ~81 lines, ~22 decision points; assign ~82 lines ~20 decisions; ci_main ~94 lines ~16 decisions (counted by if/match/&&/||/=> tokens per function).
- **Verification**: pins.rs:834-914 `inferred` mixes a DB query, word parsing (a nested `same` closure, artifact/task/ticket slug forms) and settle checks, at CC around 20. reviewer/requests.rs:745-826 `assign` is borderline, at CC around 15-17. ci_main/pass.rs:467-560 `ci_main` is overstated: CC is about 12 and its decision is already factored into `decide()`/`act_and_tell`. This makes the cluster low.
- **Impact**: Each exceeds the CC>15 guideline; policy branches are written inline.
- **Refactor direction**: Extract predicate helpers for each compound condition and one function per branch outcome.
- **Severity & priority**: Low · priority 18 · confidence 0.45
- **Status**: fixed (pins.rs, reviewer/requests.rs; ci_main/pass.rs was out of package and overstated)

### `dead-orch-7` — Pub function reached only from tests

- **Category**: Dead code
- **Pattern**: Pub function reached only from tests
- **Location**: crates/overlord/src/merge/slots.rs:1116 `ask_review_of_pr`
- **Evidence**: The only callers are crates/overlord/src/tests/merge_slots/plan.rs:149, :183 and :188. Production code calls `ask_review` directly (cli/merge.rs:592, attach.rs:383, followup.rs:43, pass.rs:285).
- **Verification**: `ask_review_of_pr` (slots.rs:1116) runs a lookup plus gate and then calls `ask_review`. Its only callers are tests/merge_slots/plan.rs:149, :183 and :188. Because those tests live in the same crate, `#[cfg(test)]` or moving it into the test module keeps them working.
- **Impact**: Production API surface kept alive only by tests. The tests exercise a lookup-plus-gate path that no production caller takes.
- **Refactor direction**: Move it into the test module as a helper, or mark it #[cfg(test)]. Production code is unchanged.
- **Severity & priority**: Low · priority 18 · confidence 0.85
- **Status**: fixed

### `react-core-4` — RC-19 whole-file compiler opt-out covers components that do not touch the table

- **Category**: react-core
- **Pattern**: RC-19 whole-file compiler opt-out covers components that do not touch the table
- **Location**: web/src/features/table/DataTable.tsx:1 ("use no memo"); components ResizeHandle:352, Search:633, NoRows:1670, PrimaryControl:1800, FilterChip:432
- **Evidence**: Line 1 is a module-level `"use no memo"` with a documented reason: TanStack Table hands back the same table object each render. The directive disables the compiler for all 2039 lines: 15 components and the useDataTable hook. ResizeHandle (props label/edge/width/min/max/onWidth/onDrag/onReset), Search (value/label/settle/onOpen/onChange), NoRows and PrimaryControl take plain props and no table object, so they are skipped for a reason that does not apply to them. It is the only `use no memo` in web/src.
- **Verification**: DataTable.tsx:1 holds the only module-level "use no memo", with its reason given at lines 3-4. ResizeHandle (352), Search (633), NoRows (1670) and PrimaryControl (1800) take plain props. FilterChip (432) is a wrong example: it receives a TanStack `column` object. The only cost is missed automatic memoisation in a few prop-only components, which is a minor performance issue. Moving them to another file is a safe, behaviour-preserving change.
- **Impact**: Those components, which re-render on every keystroke of the toolbar or on each drag tick of ResizeHandle, get no automatic memoisation, while elsewhere in the repo manual memo has been left in place for the same reason (see the RC-18 finding). The one escape hatch is wider than the bug it guards against.
- **Refactor direction**: Move the table-reading code (useDataTable, HeaderCell, BodyRow, drawCell/CellContent, Toolbar) into a file that keeps `"use no memo"`, or put the directive at the top of those functions only, and let the prop-only components (ResizeHandle, Search, NoRows, PrimaryControl, FilterChip) be compiled. The split also cuts the 2039-line file, which Biome's noExcessiveLinesPerFile would otherwise flag.
- **Severity & priority**: Low · priority 18 · confidence 0.55
- **Status**: fixed

### `react-tooling-2` — Rule 20 (never silence exhaustive-deps): suppression used as a pattern, not as an exception

- **Category**: react-tooling
- **Pattern**: Rule 20 (never silence exhaustive-deps): suppression used as a pattern, not as an exception
- **Location**: web/src: features/notify/useCountdown.ts:40,44; features/shell/Shell.tsx:38; features/chat/useGrowingBox.ts:14; features/chat/useSuggestionAnchor.ts:21; features/sessions/useClamped.ts:13; features/dock/DockTabs.tsx:68; features/chat/navigator/Navigator.tsx:199; features/chat/navigator/Minimap.tsx:245; features/chat/navigator/measureLog.ts:54; features/chat/Transcript.tsx:322; features/workspace/Alerts.tsx:173; features/chat/Composer.tsx:248; features/chat/useChipEditor.ts:167; features/plugins/PluginFrame.tsx:208,211; features/notify/NotifyShell.tsx:44; features/dock/tabs/ItemSlot.tsx:60
- **Evidence**: There are 19 `biome-ignore lint/correctness/useExhaustiveDependencies` comments in 17 non-test files. The code under web/src/components/ui/** is excluded from the rule altogether in web/biome.jsonc. The build runs React Compiler (vite.config.ts: `babel({ presets: [reactCompilerPreset()] })`), and the compiler does not read biome-ignore comments. The reasons repeat one idiom: a value the effect never reads, used as a re-run trigger. Examples: "`restart` is the trigger" (useCountdown, twice), "the route change is the trigger" (Shell), "`text` is what changes the height to fit" (useGrowingBox), "`version` is what the rows were drawn from" (measureLog). Alerts.tsx:173 says "`keys` stands for `alerts`, which is rebuilt every render", which works around an unstable upstream identity.
- **Verification**: grep finds 19 non-test `biome-ignore lint/correctness/useExhaustiveDependencies` comments in 16 files (the finding says 17); a 20th is in Navigator.stories.tsx. Each one has a written reason, which counts against the finding, but the trigger-only idiom repeats across them. At least one suppression hides a real missing dependency: Alerts.tsx:173-186 reads `alerts` (including `a.short`) while its dependencies are only `[keys]`. Most of the rest are DOM measurement in useLayoutEffect (e.g. useGrowingBox.ts:14), where re-running on a trigger is deliberate, so the defect is mild.
- **Impact**: Each comment turns off dependency checking for the whole dependency list of its hook. A later edit that reads a new prop or state value in one of these effects gets no warning, so a stale closure goes unnoticed. These hooks measure the DOM and drive timers, so their bugs show up as layout and timing glitches that are hard to trace back to a missing dependency. Each comment states a reason, but the idiom recurs, so it is not a handful of justified exceptions.
- **Refactor direction**: Make the trigger explicit so the rule passes as written. Read the trigger inside the effect (`void restart;`), or key the measuring component on it (`key={version}`), or have the hook take the trigger as a parameter that the effect reads. Move the 'read the latest value' reads into useEffectEvent, as ItemSlot and NotifyShell already do. For Alerts.tsx, make `alerts` stable at its source instead of standing in a derived `keys` for it. Keep a biome-ignore only where none of these apply, such as the mount-only reads in Composer.tsx and useChipEditor.ts.
- **Severity & priority**: Low · priority 18 · confidence 0.55
- **Status**: partly fixed

### `state-web-6` — State reset and state seeding done in Effects (RC-04 / RC-07) in Composer

- **Category**: State management
- **Pattern**: State reset and state seeding done in Effects (RC-04 / RC-07) in Composer
- **Location**: web/src/features/chat/Composer.tsx lines ~246-256 (mount effect merging kept.cited) and ~272-277 (setChosen(null) when !busy)
- **Evidence**: A mount-only effect, with `biome-ignore lint/correctness/useExhaustiveDependencies`, calls the parent's `setCited` to prepend the draft's citations read via `useState(() => composerDrafts.load(draftAt))`; a second effect `useEffect(() => { if (!busy) setChosen(null) }, [busy])` resets local state from a prop.
- **Verification**: Composer.tsx:248-256 seeds the parent's cited list in a mount-only effect behind a biome-ignore, and Composer.tsx:272-276 resets `chosen` from the `busy` prop in an effect, giving one extra render each. Both are commented as intentional, and moving the seeding into useSessionChat touches another module.
- **Impact**: Each causes an extra render pass with stale values on the first commit (the parent's `cited` and the route chosen while idle); the suppressed exhaustive-deps hides that the seeding depends on `kept` and `setCited`.
- **Refactor direction**: Seed the parent's cited list from the draft where that state is created (useSessionChat initial value keyed by session), and reset `chosen` in the send handler / derive `route` as `busy ? chosen : null` instead of an effect.
- **Severity & priority**: Low · priority 18 · confidence 0.5
- **Status**: deferred: sec-api-trust (web/src/features/chat/**)

### `complex-orch-6` — Long function, 7 params, repeated parameter clump

- **Category**: Appropriate complexity
- **Pattern**: Long function, 7 params, repeated parameter clump
- **Location**: crates/overlord/src/swarm/waiting_on.rs: fn one (line 272-441)
- **Evidence**: 169 lines, 7 params (db, key, t, row, tickets, facts, now), CC ~42. Same (db, key, tickets, now) clump as merge_fact.
- **Verification**: crates/overlord/src/swarm/waiting_on.rs:272-441 `one` has 7 parameters and about 170 lines, but like merge_fact it is a flat priority ladder of guard-clause returns: unassigned, gone, queued, pending brief, ask, question, waits, and so on. Nesting is shallow. The (db, key, now) clump is the codebase-wide calling convention, not a local smell, so a WaitCtx struct buys little. It meets the CC>15 medium bar, with low priority.
- **Impact**: Data clump repeated across functions; long match over wait kinds.
- **Refactor direction**: Introduce a context struct for the shared clump; split per WaitingKind branch.
- **Severity & priority**: Medium · priority 15 · confidence 0.55
- **Status**: fixed

### `arch-web-10` — Inconsistent page placement: full pages inside route files

- **Category**: Architecture coherence
- **Pattern**: Inconsistent page placement: full pages inside route files
- **Location**: web/src/routes/enroll.tsx (318 LOC); web/src/routes/login.tsx (181 LOC)
- **Evidence**: Every other route delegates to a feature page (routes/_authed/settings.tsx -> features/settings/SettingsPage, sessions -> SessionsPage, setup -> SetupPage). enroll.tsx and login.tsx hold the whole page, token-fragment handling (fragmentToken/takeFragmentToken/useFragmentToken) and passkey flow inline, while features/auth holds only Gate and PasskeysSection.
- **Verification**: routes/enroll.tsx holds the whole flow inline: fragmentToken (:36), takeFragmentToken (:41), useFragmentToken (:53), Enroll, AddPasskey, TokenField, SignInToAdd and SignInWithNew. routes/login.tsx holds Login, FirstPasskey and AutofillField. By contrast, the _authed routes keep only thin wrappers around feature pages, and features/auth has just Gate.tsx and PasskeysSection.tsx. This is a placement inconsistency only.
- **Impact**: Auth UI is split across routes/ and features/auth, so a reader looking for the enrollment flow in features/ misses it, and the route files cannot be reused or story-tested like other pages.
- **Refactor direction**: Move the Enroll and Login components and their helpers to features/auth/EnrollPage.tsx and features/auth/LoginPage.tsx; keep only createFileRoute + validateSearch in the route files.
- **Severity & priority**: Low · priority 15 · confidence 0.65
- **Status**: fixed

### `clarity-orch-4` — Cryptic, inconsistent single-letter parameter names

- **Category**: Code clarity
- **Pattern**: Cryptic, inconsistent single-letter parameter names
- **Location**: crates/overlord/src/merge/slots.rs:943-2570 (s: &Slot), crates/overlord/src/merge/land.rs:309-1112 and merge/callable.rs:209-366 (t: &Slot), merge/train.rs (t: &Train)
- **Evidence**: Signature scan of the slice: `s: &Swarm` 84 times, `s: &Slot` 30 times, `t: &Slot` 24 times, `t: &Train` 3 times. In land.rs/callable.rs/link_notice.rs functions take `(s: &Swarm, t: &Slot, ...)`, while slots.rs/sequenced.rs/attach.rs take `(db, key, s: &Slot)`; in train.rs `t` is a Train.
- **Verification**: In merge/, `t: &Slot` is used in callable.rs:209-366, land.rs, link_notice.rs, followup.rs, pass.rs and train_pass.rs, while `s: &Slot` is used in slots.rs:943-1676, sequenced.rs and attach.rs:162; `s` is also `&Swarm` in the same module (callable.rs:209). The inconsistency is real but is a convention-level naming issue, so low. Renaming the parameter is a safe, behaviour-preserving change.
- **Impact**: The same letter means three different types depending on file (`s` = Swarm or Slot, `t` = Slot or Train), so moving code between merge modules or reading a diff requires re-checking each signature.
- **Refactor direction**: Name the slot parameter `slot` everywhere (and `train` for Train), keeping `s: &Swarm` as the single established short form.
- **Severity & priority**: Low · priority 15 · confidence 0.65
- **Status**: fixed in merge/ except merge/pass.rs (github-app-overlordd is changing it)

### `clarity-orch-6` — Boolean trap: positional bool arguments and bool tuples

- **Category**: Code clarity
- **Pattern**: Boolean trap: positional bool arguments and bool tuples
- **Location**: crates/overlord/src/swarm/rebrief.rs:275-282,467,472 (deliver_brief); crates/overlord/src/swarm/stack.rs:123 (stack_state -> (bool, bool)); crates/overlord/src/rpc/supervisor/child.rs:97-103 (ending -> (String, bool)); crates/overlord/src/cli/merge.rs:929-933 (require_revoker -> (Option<String>, bool)); crates/overlord/src/rpc/agent_commands.rs:115-131 (optional_string non_empty)
- **Evidence**: `deliver_brief(s, key, target, &mut out, true, false)` passes tell_now and start_shells as two adjacent bare bools; stack_state returns (edited, shipped_moved) as an unnamed (bool, bool) the caller must destructure in the right order (api/routes/prompts.rs:595); ending returns whether the exit was SIGTERM as a bare bool; `optional_string(fields, kind, "since", true)` hides `non_empty`.
- **Verification**: deliver_brief (rebrief.rs:275-282) takes adjacent bools `tell_now` and `start_shells`, and its callers at 461/467/472 pass e.g. `true, false`. stack_state (stack.rs:123) returns `(bool, bool)`, ending (child.rs:97) returns `(String, bool)`, and require_revoker (cli/merge.rs:929) and optional_string (agent_commands.rs:115) also exist. These are boolean traps, low severity. Named structs are a safe change, except that the stack_state caller sits in api/routes/prompts.rs (deferred: sec-api-trust).
- **Impact**: Swapping two bools compiles and changes behaviour; call sites cannot be read without opening the signature.
- **Refactor direction**: Return small named structs (StackState { edited, shipped_moved }, Ending { code, sigterm }) and replace paired bool parameters with enums or an options struct (DeliverBrief { tell_now, start_shells }).
- **Severity & priority**: Low · priority 15 · confidence 0.6
- **Status**: partly fixed: deliver_brief, role_stack_state and optional_string take named types; stack_state keeps its bool pair for api/ (deferred: sec-api-trust), child.rs `ending` (deferred: sec-session-isolation), cli/merge.rs `require_revoker` (deferred: sec-api-trust)

### `complex-web-6` — Long function / ternary-heavy render

- **Category**: Appropriate complexity
- **Pattern**: Long function / ternary-heavy render
- **Location**: web/src/features/settings/Row.tsx:82-352 Row
- **Evidence**: ~270-line memo component with ~37 ternaries and ~12 &&/||; computes ids with nested ternary (`text === "" ? "" : rest === "" ? ... : ...`) and mixes focus management (hadFocus ref, rAF, effect) with a long JSX tree rendering title, badges, notes, details, warning, control, reset.
- **Verification**: Row at settings/Row.tsx:82-349 takes only 4 props. Most of its ternaries are declarative conditional JSX. The focus restoration logic (hadFocus, rAF, effect) is about 25 lines at 95-127, and the nested ternary for the description ids at 134 is minor. describedBy already exists and the control is rendered separately, so this is comprehension friction only: low.
- **Impact**: Settings row rendering and focus-restoration logic are coupled; every setting type passes through this body.
- **Refactor direction**: Extract useRowFocus (hadFocus/focusControl/effect), RowHeading, RowNotes and RowDescription components; replace nested ternary ids with a small describedByIds() helper.
- **Severity & priority**: Low · priority 15 · confidence 0.45
- **Status**: fixed

### `complex-web-7` — Long function / mixed concerns

- **Category**: Appropriate complexity
- **Pattern**: Long function / mixed concerns
- **Location**: web/src/features/chat/SessionChat.tsx:39-319 SessionChat
- **Evidence**: ~280-line component, ~25 ternaries, ~11 &&/||, 5 hook calls plus several inline useCallback/useMemo/effects; builds the `view` switch JSX inline in useMemo (phone vs desktop) and registers cite channels in an effect.
- **Verification**: SessionChat at SessionChat.tsx:39-319 already delegates its state to useSessionChat. What remains is the cite-channel effect (around 81-89), the phone/desktop title variants (around 120-155) and layout JSX. Extracting useCiteChannel and a ChatHead is a modest readability gain, not a measurable maintenance cost, so low.
- **Impact**: Cite-channel wiring, send counting, phone/desktop header layout and transcript composition share one body.
- **Refactor direction**: Extract useCiteChannel(session), ChatHead (phone/desktop variants) and keep SessionChat as layout only.
- **Severity & priority**: Low · priority 15 · confidence 0.45
- **Status**: deferred: sec-api-trust (web/src/features/chat/**)

### `complex-web-12` — Long function

- **Category**: Appropriate complexity
- **Pattern**: Long function
- **Location**: web/src/features/settings/McpServers.tsx:311-499 AddServerDialog; web/src/features/usage/Usage.tsx:244-420 Details
- **Evidence**: AddServerDialog ~188 lines (5 props); Details ~176 lines (5 props); both inline several field/branch blocks in one JSX tree.
- **Verification**: AddServerDialog (McpServers.tsx:311-~499) and Details (Usage.tsx:244-~420) are long single-purpose components. Each has one caller (McpServers.tsx:577, Usage.tsx:567). The finding itself rates them low, and extracting named sub-blocks is safe.
- **Impact**: Moderate: each is a single-purpose form/panel but too long to scan; deep JSX nesting (Usage.tsx:590, McpServers.tsx:605 put `if` at 16+ columns inside callbacks).
- **Refactor direction**: Extract per-transport field groups from AddServerDialog and per-section blocks from Details into named components.
- **Severity & priority**: Low · priority 15 · confidence 0.55
- **Status**: partly fixed

### `dead-daemon-4` — Unreferenced public constructor

- **Category**: Dead code
- **Pattern**: Unreferenced public constructor
- **Location**: crates/overlord/src/config/row.rs: When::is_not (l.438-443)
- **Evidence**: rg -w is_not crates/ returns only the definition. The one place that needs an IsNot condition (src/tests/config_settings.rs:163) builds WhenTest::IsNot directly, and production rows use only When::is.
- **Verification**: config/row.rs:438 defines When::is_not, and a grep over crates/ finds no caller besides the definition. It is a single unused constructor.
- **Impact**: This is unused API surface on the settings-row schema type.
- **Refactor direction**: Delete When::is_not, or make the test call it instead of building WhenTest::IsNot directly.
- **Severity & priority**: Low · priority 15 · confidence 0.9
- **Status**: deferred: sec-api-trust (config/row.rs)

### `dead-daemon-5` — Unreferenced public method

- **Category**: Dead code
- **Pattern**: Unreferenced public method
- **Location**: crates/overlord/src/watcher/calibration.rs: since_start (l.89-92)
- **Evidence**: rg -w since_start crates/ returns only the definition (the one other match is an unrelated test name in session_files/tools.rs:200). No production code or test calls it.
- **Verification**: watcher/calibration.rs:90 defines since_start. A grep with -w over crates/ finds only the definition, so the method is unused.
- **Impact**: It is dead surface on the calibration record type.
- **Refactor direction**: Delete the method.
- **Severity & priority**: Low · priority 15 · confidence 0.9
- **Status**: fixed

### `dead-daemon-8` — Stale module references in crate doc

- **Category**: Dead code
- **Pattern**: Stale module references in crate doc
- **Location**: crates/overlord/src/lib.rs: crate doc (l.1-6)
- **Evidence**: The doc lists modules `roles` and `channels` ("`channels`' scout.json"), but neither appears in the lib.rs `pub mod` list, and rg 'mod channels' finds only overlord-core's guard rules.
- **Verification**: The crate doc at lib.rs:2 names `roles` and `channels`, but neither is a pub mod in lib.rs. The only `mod channels` in crates/ is overlord-core/src/guard/rules/mod.rs:3, which is unrelated.
- **Impact**: The crate's table of contents names subsystems that no longer exist.
- **Refactor direction**: Remove `roles` and `channels` from the doc sentence.
- **Severity & priority**: Low · priority 15 · confidence 0.9
- **Status**: fixed

### `dead-orch-5` — Unreferenced constant duplicated as SQL literals

- **Category**: Dead code
- **Pattern**: Unreferenced constant duplicated as SQL literals
- **Location**: crates/overlord/src/swarm/parts.rs:479 `BY_MIGRATION`
- **Evidence**: `rg -w BY_MIGRATION crates` returns only the definition. The value 'migration' is hard-coded in SQL in crates/overlord-db/src/migrations.rs:4271, :4612 and :4903, a crate that cannot depend on `overlord`.
- **Verification**: swarm/parts.rs:479 `BY_MIGRATION` has no reader in crates/overlord/src. The 'migration' value is written as SQL literals in overlord-db/src/migrations.rs:4271, :4612 and :4903, and asserted as a string in tests/prompt_stacks.rs:420. The constant falsely suggests it is the single source of that value. It is a single unused item.
- **Impact**: The constant looks like the single source of the revision `by` value, but nothing reads it. Changing it would silently diverge from what migrations write.
- **Refactor direction**: Delete the constant. If a shared name is wanted, define it in overlord-db next to the migrations, where both sides can use it.
- **Severity & priority**: Low · priority 15 · confidence 0.8
- **Status**: deferred: sec-api-trust (swarm/parts.rs)

### `dead-orch-6` — Unreferenced method

- **Category**: Dead code
- **Pattern**: Unreferenced method
- **Location**: crates/overlord/src/merge/slots.rs:104 `SlotState::has_pr`
- **Evidence**: `rg -w has_pr crates` returns only the definition. The sibling predicates `is_live` and `is_open` are used.
- **Verification**: I searched `crates` and `web/src` for `has_pr`. The only hit is the definition at crates/overlord/src/merge/slots.rs:104, while its sibling predicates `is_live` and `is_open` are used. It is a single unused method.
- **Impact**: Small: an unused predicate on a core state enum.
- **Refactor direction**: Delete the method.
- **Severity & priority**: Low · priority 15 · confidence 0.9
- **Status**: fixed

### `design-daemon-6` — Unnecessary Indirection (KISS)

- **Category**: Design principle adherence
- **Pattern**: Unnecessary Indirection (KISS)
- **Location**: crates/overlord/src/upgrade/run.rs:151-164 settle
- **Evidence**: `fn settle(db, env, installed, read_last, now, by)` only forwards to `advise::settle_open(db, env, read_last.as_ref(), installed, now, by)` with the arguments reordered.
- **Verification**: upgrade/run.rs:153-164 `settle` only reorders its arguments and forwards to advise::settle_open; it is called 3 times (lines 171, 205, 297). Its doc comment adds some meaning, but the wrapper itself adds no logic.
- **Impact**: A reader must open two functions with differently ordered parameters to learn what settling does; the wrapper adds no logic.
- **Refactor direction**: Call `settle_open` directly at the call sites and delete the wrapper.
- **Severity & priority**: Low · priority 15 · confidence 0.7
- **Status**: deferred: sec-node-hardening (upgrade/**)

### `react-tooling-3` — Rule 5 / lint hygiene: stale lint override pointing at a file that no longer exists

- **Category**: react-tooling
- **Pattern**: Rule 5 / lint hygiene: stale lint override pointing at a file that no longer exists
- **Location**: web/biome.jsonc: overrides[0] (`"includes": ["src/lib/fuzzy.ts"]`, noNonNullAssertion off)
- **Evidence**: web/biome.jsonc turns off style/noNonNullAssertion for `src/lib/fuzzy.ts`, but web/src/lib/ has no fuzzy.ts. Its files are announce, copy, heightVar, keys, links, loginTab, media, motion, motionFeatures, storage, useWidth, utils and webauthn. A search for non-null assertions (`\w!\.`) in non-test web/src code finds none.
- **Verification**: web/biome.jsonc:29-32 turns off noNonNullAssertion for `src/lib/fuzzy.ts`. No fuzzy* file exists under web/src: glob returns nothing, and grep for 'fuzzy' in web/ matches only biome.jsonc and bun.lock. The override is dead and can be deleted with no change in behaviour.
- **Impact**: This exemption from a type-safety rule now matches nothing. If a file is created at that path again, it silently starts with non-null assertions allowed. A reader of the config is also misled about where the codebase allows `!`.
- **Refactor direction**: Delete the override block. If the fuzzy matcher now lives elsewhere and still needs `!`, add a local biome-ignore with its reason at that site instead.
- **Severity & priority**: Low · priority 15 · confidence 0.95
- **Status**: fixed

### `clarity-daemon-5` — Misleading constant name

- **Category**: Code clarity
- **Pattern**: Misleading constant name
- **Location**: crates/overlord/src/daemon/boot.rs:21-22 (SNAPSHOT_SECONDS), uses at 205, 261, 304-305, 319; daemon/events.rs:6
- **Evidence**: `pub const SNAPSHOT_SECONDS: Duration = Duration::from_secs(60)` is typed Duration (so 'SECONDS' is redundant and wrong as a unit) and, by its own doc comment, is 'the wait between two rounds of passes once restored', not a snapshot interval. The doc comment just repeats the identifier in parentheses (`(SNAPSHOT_SECONDS)`), and PARTIAL_GAP's comment hard-codes 'the round's own minute' and 'twelve times sooner', coupling prose to the value 60.
- **Verification**: SNAPSHOT_SECONDS (daemon/boot.rs:22) is a Duration, so the SECONDS suffix is redundant. The "misleading, not a snapshot" claim is overstated: the parenthetical keeps the ported TS name on purpose (module doc line 4, 'Decision 7'), the round's first pass is PassName::Snapshot, and swarm/snapshot.rs:3 describes running the snapshot every SNAPSHOT_SECONDS. PARTIAL_GAP's prose does hard-code 'twelve times sooner'.
- **Impact**: Readers look for a snapshot/backup mechanism; changing the constant leaves the PARTIAL_GAP comment false.
- **Refactor direction**: Rename to ROUND_INTERVAL (or ROUND_WAIT) and update daemon/events.rs:6 and callers; drop the numeric claims from PARTIAL_GAP's comment or phrase them relative to the constant.
- **Severity & priority**: Low · priority 12 · confidence 0.5
- **Status**: deferred: sec-session-isolation (daemon/boot.rs)

### `clarity-web-4` — Inconsistent naming of duration formatters

- **Category**: Code clarity
- **Pattern**: Inconsistent naming of duration formatters
- **Location**: web/src/features/chat/turn.ts:13 spanOf; web/src/features/settings/VaultPane.tsx:45-60 timeLeft (MINUTE_MS, HOUR_MINUTES); packages/core/src/time.ts:57 spanShort (shared)
- **Evidence**: The shared time module names its span formatter `spanShort` (largest unit only). chat/turn.ts adds `spanOf` for a two-unit span ('2m 14s'), a name that does not say how it differs from spanShort. VaultPane.tsx re-derives hours and minutes with its own MINUTE_MS and HOUR_MINUTES constants to print `1h 5m left`, the same two-unit shape as spanOf. That gives three formatter names and two unit conventions for one concept.
- **Verification**: spanOf (chat/turn.ts:13) and spanShort (packages/core/src/time.ts:57) do exist with names that don't separate two units from one. VaultPane.timeLeft (VaultPane.tsx:45-60) is not a copy of spanOf: it floors to minutes, prints `1h 0m` where spanOf prints `1h`, and never shows seconds. Routing timeLeft through spanOf would change its output, so only the spanOf rename and move is behaviour-preserving.
- **Impact**: A reader choosing a span format cannot tell from `spanOf` and `spanShort` which one gives which output, and VaultPane's copy shows the two-unit formatter was not found when it was needed.
- **Refactor direction**: Rename `spanOf` to `spanTwoUnits` (or `spanLong`) and move it next to `spanShort` in core/time. Have VaultPane.timeLeft call it on `untilMs - now` and keep only its 'Closing' and 'Under a minute left' wording.
- **Severity & priority**: Low · priority 12 · confidence 0.5
- **Status**: deferred: sec-api-trust (chat/turn.ts; VaultPane is secrets settings)

### `complex-orch-14` — Long function, 6 params

- **Category**: Appropriate complexity
- **Pattern**: Long function, 6 params
- **Location**: crates/overlord/src/merge/ci_red.rs: fn tell_red_checks (line 167-304)
- **Evidence**: ~137 lines, 6 params, depth ~5.
- **Verification**: `tell_red_checks` (crates/overlord/src/merge/ci_red.rs:167-304) is about 137 lines with 6 params and one caller (pass.rs:578). Building the prose (~255-275) is a small part of the function; the loop mostly does idempotent telling. This is minor friction only.
- **Impact**: Message building and sending interleaved.
- **Refactor direction**: Build message text in a pure fn; send separately; group params.
- **Severity & priority**: Low · priority 12 · confidence 0.55
- **Status**: fixed

### `design-daemon-7` — Speculative Feature (YAGNI)

- **Category**: Design principle adherence
- **Pattern**: Speculative Feature (YAGNI)
- **Location**: crates/overlord/src/config/daemon.rs:230-238 Mode0600; crates/overlord/src/plugins/grants.rs:120-150 AsComponent
- **Evidence**: Two private extension traits each have exactly one implementation (Mode0600 for std::fs::OpenOptions wrapping OpenOptionsExt::mode(0o600); AsComponent for serde_json::Value converting to McpServerComponent) and no other implementors in the workspace, tests included.
- **Verification**: config/daemon.rs:230-238 (Mode0600 on OpenOptions) and plugins/grants.rs:120-151 (AsComponent on serde_json::Value) are private traits with exactly one impl each; grep finds no other implementors. A free function would do in both cases.
- **Impact**: Trait-plus-impl boilerplate where a plain function would do; readers look for other implementors that don't exist.
- **Refactor direction**: Replace each with a free function (`fn component(value: Value, name: String) -> Option<McpServerComponent>`; call `OpenOptionsExt::mode(0o600)` inline).
- **Severity & priority**: Low · priority 12 · confidence 0.8
- **Status**: fixed (grants.rs only)

### `clarity-orch-8` — Magic number repeated

- **Category**: Code clarity
- **Pattern**: Magic number repeated
- **Location**: crates/overlord/src/swarm/checkout_guard.rs:101-103 (alert_body)
- **Evidence**: The list cap `30` appears three times in three lines: `.take(30)`, `files.len() > 30`, `files.len() - 30`.
- **Verification**: checkout_guard.rs:101-103 repeats the literal 30 three times: `.take(30)`, `files.len() > 30` and `files.len() - 30`. Extracting a named constant is trivial and safe.
- **Impact**: Changing the cap needs three coordinated edits; the value's purpose (how many files an alert lists) is unnamed.
- **Refactor direction**: Extract `const LISTED_FILES_MAX: usize = 30;` and use it in all three places.
- **Severity & priority**: Low · priority 10 · confidence 0.85
- **Status**: fixed

### `clarity-orch-7` — Names describing port origin rather than intent

- **Category**: Code clarity
- **Pattern**: Names describing port origin rather than intent
- **Location**: crates/overlord/src/swarm/set_model.rs:80-87 (py_repr, py_repr_pid) and uses at 392, 564-566, 693-694
- **Evidence**: `py_repr`/`py_repr_pid` are documented as "Python's `repr()` of a value that may be `None`"; they format refusal messages in a Rust codebase with no Python, so the name refers to the implementation the code was ported from.
- **Verification**: set_model.rs:80-87: py_repr and py_repr_pid are named after Python repr semantics ("None"), which the doc comment ties to the refusal-message format. The name describes the origin rather than the output. It is a trivial naming issue, and renaming it is safe.
- **Impact**: A maintainer must know Python's repr semantics to understand what a refusal message looks like.
- **Refactor direction**: Rename to what they produce, e.g. `quoted_or_none` / `pid_or_none`, and say in the doc comment that the format is kept byte-compatible for existing messages if that is the constraint.
- **Severity & priority**: Low · priority 8 · confidence 0.5
- **Status**: fixed

### `dead-web-4` — Unreferenced exported types and constants

- **Category**: Dead code
- **Pattern**: Unreferenced exported types and constants
- **Location**: web/src/env.ts: EnvSchema; features/theme/colourTheme.ts: KeepRefusal, ColourThemes; features/artifacts/ArtifactCite.tsx: ChatToOpen; chat/navigator/Minimap.tsx: MapView; processes/RowActions.tsx: RowActionHandlers; table/features.ts: ListColumnMeta; table/DataTable.tsx: FlashTone, SecondaryTool; notify/notify.ts: NoticeInput; chat/composerKeys.ts: ComposerKeys; dock/DockProvider.tsx: ItemPage; usage/ForecastPlot.tsx: Geometry, TOP; notify/Bell.tsx: CENTRE_SHORTCUT; lib/copy.ts: COPIED_MS; theme/colourTheme.ts: applyColourTheme; reading/reading.ts: applyReading, readingNow
- **Evidence**: Each is exported but rg -w across web/, packages/, plugin-sdk finds uses only in the defining file (or its tests).
- **Verification**: Several items are only referenced in their own file: CENTRE_SHORTCUT (Bell.tsx:11), COPIED_MS (copy.ts:5), FlashTone and SecondaryTool (DataTable.tsx:1852,556), ListColumnMeta (features.ts:36), TOP and Geometry (ForecastPlot.tsx:15,38). The list is overstated, though. EnvSchema, applyReading, readingNow and applyColourTheme are imported by tests (env.test.ts:2, reading.test.ts:3, colourTheme.test.ts:11). ColourThemes, KeepRefusal, NoticeInput, ComposerKeys, MapView and ItemPage are the types in exported signatures (colourTheme.ts:45,79; notify.ts:51; composerKeys.ts:126; Minimap.tsx:73), where exporting them is idiomatic. Only a narrow subset is worth un-exporting.
- **Impact**: Unneeded `export` keywords widen module APIs and hide which symbols are truly shared.
- **Refactor direction**: Drop `export` on each (keep where a test imports it deliberately).
- **Severity & priority**: Low · priority 6 · confidence 0.5
- **Status**: fixed

## Needs a human

- `arch-orch-3` — crates/overlord/src/swarm <-> crates/overlord/src/merge (swarm/status.rs:22-24, swarm/waiting_on.rs:13-18, swarm/links.rs:13-15, swarm/pr_facts.rs:35-38, swarm/reassign.rs:16 ; merge/attach.rs:25, merge/callable.rs:40, merge/ci_red.rs:32, merge/followup.rs:25, merge/land.rs:53, merge/link_notice.rs:20, merge/pass.rs:41, merge/post_merge.rs:30, merge/sequenced.rs:27, merge/train_pass.rs:34): Circular dependency between sibling subsystems. The module cycle is real: Swarm is imported in 9 merge files plus swarm::pr_set in merge/attach.rs:25, and swarm/{status,waiting_on,links,pr_facts,pr_set,table,reassign,dispatch} import merge. But merge and swarm are modules of one crate, so the claim that neither can be compiled or tested alone is false. Swarm has 10 fields, not 9, and merge uses `env` (merge/pass.rs:304) but never `.host`, contradicting the stated narrow capability set. The proposed context-type extraction is a broad redesign rather than a contained fix.
- `clarity-daemon-7` — crates/overlord/src/mimic/{control,reads,accounts,gateway,hub}.rs (`of(env)`); hindsight/bank.rs:81; hindsight/hooks.rs:25; memory/hooks.rs:35; lavish/tools.rs:32; config/daemon.rs:156; upgrade/panel.rs:212; backup/naming.rs:30 (Retention::of(seconds)); ci_main/github.rs:167 (Run::of(commit, repo)); mcp_auth/login.rs:92 (Redirect::of(url)); store/tickets.rs:107 and watcher/store.rs:74 (`of(r: &Row)`): Ambiguous constructor name `of` and mixed `new`/`of`/`one`/`row` conventions. `fn of(` appears in at least 41 files across crates/overlord/src, including api/, cli/, mimic/, hindsight/, backup/naming.rs:30, ci_main/github.rs:167 and mcp_auth/login.rs:92. That looks like the repo's established factory idiom, not an accident. The overloaded meanings are real but small, and renaming across ~41 files (some in the deferred api/ and guard/ areas) is high churn for little gain.
- `complex-orch-17` — crates/overlord/src/swarm/waits.rs: fn declare_wait_here (line 211-296, 7 params); swarm/part_edit.rs: next_layer (139 lines, 5 params), promote_rules (112 lines, CC ~30), patch_rule (86 lines, CC ~28): Long function, 6-7 params. `declare_wait_here` (swarm/waits.rs:211-296) does take 7 params, but it is a linear validate-then-transaction function with a single caller (waits.rs:204). `promote_rules` (swarm/part_edit.rs:700-812) is about 112 lines with cyclomatic complexity about 15, not 30. This grab-bag finding has no concrete defect beyond length.
- `state-rustlib-3` — crates/overlord-core/src/state.rs :: thread_local LOG_SINK, set_log_sink, log_sink (l.224-239): Hidden per-thread state with a multi-site set/clear protocol. crates/overlord-core/src/state.rs:224-239 does hold a thread_local LOG_SINK, set and cleared by cli/mod.rs run_leaf (l.652, 659, and the Unsink guard at l.624-630) and read in telemetry/subscriber.rs:109,141 and telemetry/otel.rs:397. The protocol is documented in comments and contained in one dispatcher. The claimed loss of logs from verbs that spawn their own threads is hypothetical: no such verb was shown. The proposed span-based rewrite changes how telemetry routes logs, so it is not clearly a safe refactor that keeps behaviour.

- `arch-orch-2` (follow-up): `sweeper/broadcast.rs::owners` reads a ticket's session as a non-null string, so a resolved note on an unassigned ticket makes the read fail and the whole broadcast pass fails for every recipient. Routing it through `store::tickets::ticket_session_of` would fix it but changes behaviour: a bug fix for its own task.
- `design-rustlib-1` (deferred, but a behaviour question): a GitHub check in state `STALE` reads as pending in `overlord-core/src/github.rs` (`check_reads`, `checks_of`) and as a failure in `ci_main` (`parse_run`, `actions.rs`). Which reading is right is a product decision; unifying it is a behaviour change.
- `design-daemon-2`: `tool_pins::at_least` and `doctor::host::at_least` now share their comparison loop but still read versions differently (leading `v`; a non-numeric part is 0 in one, NaN — too old — in the other), pinned by `the_pins_and_the_doctor_compare_versions_each_their_own_way`. Whether they should agree is a behaviour decision.

## Considered but not flagged

- `arch-orch-7` — crates/overlord/src/swarm/mod.rs Swarm:19-45, Swarm::of:75-93: Service-locator struct with production wiring reaching into unrelated subsystems. Refuted: Swarm (swarm/mod.rs:73-98) is a deliberate seam bundle whose doc states 'tests replace every field', so testability is not blocked, and Swarm::of is its production composition point. It has 10 fields; Debug lists 9 with finish_non_exhaustive, so it does not have to change with every new field. Narrowing every verb's parameters is a broad redesign with no concrete defect behind it.
- `arch-rustlib-2` — crates/overlord-db/src/state/ (kinds.rs Kind/EntityTable/UpgradeBody, upgrade_fold.rs, fold.rs, projector.rs, seed.rs, …: Shotgun surgery / misplaced domain logic: the upgrade lifecycle lives half in the db crate. Refuted: state/mod.rs:1-3 documents that the fact log, its fold and its projector exist for the upgrade entity, and that the other entities were removed on purpose (Decision 15). With one entity (EntityTable ALL len 1), splitting it into a generic fold plus a trait or function table is a premature abstraction. A new fact kind touches 3 files, below the rubric's 5+ threshold. The doctor's replay/seed/rebuild (doctor.rs:13) and the db tests (tests/state.rs:637+) rely on the fold living in overlord-db.
- `arch-web-8` — web/src/features/settings/Callout.tsx; web/src/features/theme/ThemeSection.tsx:23; web/src/features/auth/PasskeysSectio…: Design-system primitive owned by a feature. Refuted: DESIGN.md:193 deliberately scopes the toned box to settings rows ('A tone appears only inside features/settings/Callout'). 18 of its 20 importers are inside features/settings. The only two outside users, theme/ThemeSection.tsx:23 and auth/PasskeysSection.tsx:8, are sections rendered inside the settings page (SettingsPage.tsx:34/359), so the placement is a documented design choice, not a misplaced primitive. The finding's '10 importers' count is also wrong: there are 20.
- `complex-daemon-10` — crates/overlord/src/supervisor/stagnation.rs: pub async fn check (l.755-864); fn notify_main (l.~717, 8 params, allow): Long function / compound conditions. Refuted: crates/overlord/src/supervisor/stagnation.rs:717-726 has the allow on `notify_main` with a documented reason ("splitting it would thread the same eight fields"), which is a deliberate design choice. `check` (l.755-864) already delegates its decision to `assess` and its delivery to `notify_main`/`clear_recovered`, so the proposed gather→decide→deliver split mostly exists already.
- `complex-daemon-11` — crates/overlord/src/secrets/store.rs (l.~276-300: write_on 9 params, record 8 params, allow); crates/overlord/src/store…: Parameter count (suppressed lint). Refuted: The evidence is wrong. `write_on` (secrets/store.rs:283) takes 8 parameters, not 9, and `record` (l.243) takes 7 and carries no allow. Both allows give documented reasons ("one row's columns and its journal entry"; task_links.rs:436 "...: one link"). The callers are few: `write_on` has 2 (store.rs:272, self_service.rs:427) and `insert_pending` has 1 (merge/slots.rs:1220), so no identity tuple is repeated across callers.
- `complex-daemon-12` — crates/overlord/src/daemon/compose.rs: pub fn parts (l.219-380); crates/overlord/src/config/settings.rs: pub fn setting…: Long function, linear builder. Refuted: daemon/compose.rs:214-218 `parts` carries an explicit allow with a reason ("the lines later layers append go between the two statements"), which makes it a deliberate wiring list. config/settings.rs:230-402 `settings` is an ordered row placement whose comments explain each position (Models lead, Sessions/MCP order). Splitting it per group would scatter the ordering invariant, which is a counter-signal. Straight-line code like this is not a defect under the rubric.
- `complex-orch-10` — crates/overlord/src/swarm/fallback.rs: fn handle (line 366-532): Long function, deep nesting. Refuted: `Run::handle` (crates/overlord/src/swarm/fallback.rs:366-532) is long, about 165 lines, but it runs straight down a chain of early returns: resolve error, target == r.model, covered, move failure. Its cyclomatic complexity is about 12–14, not 33, and nesting is shallow. Writing the override before the move is a deliberate ordering, documented in the comment at ~443, so splitting decide/apply would gain little.
- `complex-orch-16` — crates/overlord/src/rpc/agent_commands.rs: fn AgentCommand::parse (line 150-277): Long function, deep nesting. Refuted: `AgentCommand::parse` (crates/overlord/src/rpc/agent_commands.rs:150-277) is one flat dispatch match: each arm is a few lines using the shared `strict`/`optional_string`/`required_string`/`images_of` helpers. The manual `match fields.get(..)` occurs only once each, for `limit` and `summarize`, so it is not repeated per field. Nesting reaches about 4, not 6.
- `complex-rustlib-1` — crates/overlord-core/src/ticket_history.rs: slot_event_entry (l.289-404): High cyclomatic complexity + long function. Refuted: slot_event_entry (crates/overlord-core/src/ticket_history.rs:289-404) is a flat string-to-message match in which nearly every arm has its own text and its own detail parsing. A table of templates would only add indirection. The cited callers are wrong: the only production caller is merge/slots.rs:478; db/history.rs calls merge_event_entry, and node/offline.rs and swarm/waits.rs do not call either function.
- `complex-rustlib-10` — crates/overlord-core/src/cli/mod.rs: resolve (l.220-270): Long function with nested early returns. Refuted: cli/mod.rs:220-270 is a linear sequence: walk, parse with three error arms, descend, build the result. The guard at l.235-241 is a single readable condition, and the function is about 50 lines with no deep nesting. Extracting a predicate would add indirection for little gain.
- `complex-rustlib-11` — crates/overlord-db/src/state/kinds.rs: to_value (l.258-312) and parse (l.314-360): High cyclomatic complexity. Refuted: kinds.rs:258-312 (to_value) and 314-360 (parse) are paired per-kind matches with one short arm per variant. The sync risk is covered by the round-trip test at kinds.rs:535-538, which asserts parse(to_value(b)).to_value() == to_value(b). A serde-tagged derive does not fit: the kind is stored outside the body, and keys must stay sorted for TS parity.
- `complex-rustlib-4` — crates/overlord-db/src/migrations.rs: auto_merge_step (l.2026-2158), shared_parts (l.4637-4754), shared_parts_stacks (l…: High cyclomatic complexity + deep nesting (migration step). Refuted: These are shipped one-shot data migration steps in crates/overlord-db/src/migrations.rs, which are frozen and must never change; the finding itself recommends not rewriting them. This is the 'frozen shipped migration code' counter-signal.
- `complex-rustlib-5` — crates/overlord-db/src/history.rs: create_and_backfill (l.83-236): Long function. Refuted: create_and_backfill (crates/overlord-db/src/history.rs:83-236) is 'Step 54', a shipped migration backfill that runs once and is frozen. The five sources already go through the shared placed() helper (l.70). Extracting per-source functions would mean editing frozen migration code for no behavioural or maintenance gain.
- `complex-rustlib-6` — crates/overlord-core/src/exec.rs: RealExec::run_async (l.570-~640) and run (l.522-564): Long function / mixed levels of abstraction. Refuted: In crates/overlord-core/src/exec.rs, run (l.522-568) and run_async (l.570-636) already share their lifecycle logic: command(), the Stopping state machine (advance/stop/next), ran() for the result, cannot_start, spawn_error and own_group. Kill and reap semantics therefore change in one place. What is left differs inherently between threads and a tokio::select pump.
- `complex-rustlib-7` — crates/overlord-db/src/state/upgrade_fold.rs: command (l.157-239): High cyclomatic complexity (state fold). Refuted: upgrade_fold.rs:157-239 is one flat match over the UpgradeBody variants. Every arm except Requested is 1-4 lines, so splitting it into one function per variant moves branches around without removing any. The two fresh_row literals (l.167-178, l.187-198) list the row's 10 columns explicitly and in sorted order, deliberately mirroring the SQL row. Only two literals exist, and the claim that the column list also appears in 'evolve_upgrade's callers' is unverified.
- `complex-rustlib-8` — crates/overlord-core/src/placement.rs: place (l.199-254): Branching complexity in a pure function. Refuted: placement.rs:199-254 reads as an ordered list of early-return rules matching the module doc ('first match wins'). The least-loaded loop with its tie flag is 12 lines (l.240-251), and the tie-goes-to-Central result is explicit at l.252-256. It is not a defect.
- `complex-rustlib-9` — crates/overlord-core/src/cli/argv.rs: arg (l.320-385): High cyclomatic complexity. Refuted: argv.rs:320-385 maps OptKind variants one-to-one onto clap builders. The claimed inconsistency is false: OptKind::Strings has no `default` field and OptKind::Int has no `choices` field, so each arm handles exactly the fields its variant carries. The shared choices closure already factors the repeated part.
- `complex-web-10` — web/src/features/chat/ModelPicker.tsx:184-421 ModelPicker: High parameter count / long function. Refuted: There are 12 props (ModelPicker.tsx:184-197), but option building and search filtering already live in useModelPicker (ModelPicker.tsx:~218). The body holds key handling, the group render and the popover. The claimed mix of concerns is not there, and onOpen is also used independently by the Alt+P hotkey (line ~244).
- `complex-web-13` — web/src/features/chat/useChipEditor.ts:142-325 useChipEditor: Long hook with many branches. Refuted: The proposed refactor already exists. useChipEditor uses useReducer(editorReducer), imported from @overlord/core/chat/editor (useChipEditor.ts:13,147). Pure helpers (withWritten, browserEdit, promotionOf, copyWire, settledCaret at lines 49-122) are already outside the hook, which is now mostly refs and DOM effects.
- `dead-orch-10` — crates/overlord/src/cli/access.rs:242 `of_vigie`: Pub function reached only from tests. Refuted: The evidence is incomplete. Besides the access.rs tests, `of_vigie` is also used by the contract test tests/vigie_verbs.rs:251, which checks every leaf in the pinned Vigie OpenAPI fixture (tests/fixtures/vigie-openapi.json `VerbLeaf`) against `access_of`. That is an active drift check against Vigie's published access classes, including the documented `loup` alias, so deleting it would remove a deliberate compatibility check. At most it could be marked `#[cfg(test)]`.
- `dead-orch-9` — crates/overlord/src/swarm/stack.rs:279 `check_stack`: Pub function reached only from tests. Refuted: `check_stack` (stack.rs:279) is a one-line wrapper over `check_with`, which is the production path through `check_part_change` (stack.rs:619). The module doc (stack.rs:24-27) already says each save runs the check via [`check_part_change`], so it does not send readers down the wrong path. What remains is a thin public entry point used by tests in stack.rs and tests/prompt_stacks.rs:541, and that is negligible.
- `dead-rustlib-5` — crates/overlord-db/src/state/projector.rs: shadow_states (lines 87-94); re-export in crates/overlord-db/src/state/mod.r…: Unreferenced export (no caller anywhere, including tests). Refuted: The claim that no test calls it is false. crates/overlord-db/src/tests/state.rs imports shadow_states (line 25) and uses it as the observation function of property tests P1 (906-907) and P5 (990). Its doc comment "the shadow side of the properties" refers to exactly these tests, and deleting it would break them.
- `dead-rustlib-8` — crates/overlord-db/src/migrations.rs (38 items, e.g. WATCHERS_TABLE:26, MERGE_SLOT_TABLE:2369, SESSIONS_MAIN:3241); cra…: Over-wide `pub` visibility hides dead code from rustc's dead_code lint. Refuted: Several of the cited examples are pub because they appear in pub signatures, so they cannot be made private: ApiErrorBody is returned by pub fn api_error_body (http.rs:178), InProcessReply is part of pub type InProcessHandler (http.rs:22), RawReply is the return type of a pub method (http.rs:494), and ShadowDiff/DiffCell/ByOwner are returned by pub fn shadow_diff (shadow.rs:64). Narrowing them would hit private_interfaces. The remaining bulk is migrations.rs SQL consts inside shipped migration steps, where narrowing gains little. The general point about pub hiding dead code holds, but the evidence and the medium severity do not.
- `dead-web-2` — web/src/features/chat/navigator/looks.ts: LOOK_LABELS (line 20): Production export used only by a story. Refuted: Only Navigator.stories.tsx:21,570-571 uses LOOK_LABELS. But looks.ts:19 documents it as deliberate ('What each look is called, and what it is, for the stories.'), keeping each look's label next to its drawing code. It is also a tree-shaken constant, so moving it buys almost nothing.
- `dead-web-3` — web/src/features/chat/navigator/Navigator.tsx (CONTENTS_GUTTER, ICONS_GUTTER, MINIMAP_GUTTER, ICONS_WIDTH, NAV_EDGE, NA…: Exports and props that only tests reach. Refuted: The Navigator.tsx and Minimap.tsx helpers are pure functions exported so Contents.test.tsx, Navigator.test.tsx, Minimap.test.ts and Minimap.render.test.tsx can test them, which follows the repo's tests-as-spec convention; mapFillsColumn is also used by Navigator.stories.tsx:22. Moving them to a sibling module is churn with no defect behind it. The one real item is StatusBadge `wordy` (StatusBadge.tsx:43,62,74), passed only by StatusBadge.test.tsx:13: an unused prop branch, trivial on its own.
- `design-daemon-5` — crates/overlord/src/processes/host.rs:33-41 kill_group; crates/overlord/src/processes/runner.rs:283-291 kill_group; cra…: Duplicated Logic (DRY). Refuted: The three bodies share about three lines, and their different guards are deliberate. runner.rs:283 kills a group it spawned itself. terminal/orphans.rs:41 sits behind a `Processes` test seam and is called only after its start-time identity check (module doc lines 1-4). host.rs:33 guards with leads_group because a service pid comes from outside. Merging them would couple different safety contexts: the duplication is cheaper than the wrong abstraction.
- `react-arch-1` — web/src/features/workspace/Page.tsx WorkspacePage (replied state + useEffect, ~lines 53-70; onDone ~lines 84-89): Rule 2/6: optimistic overlay of server data kept in a parallel useState and synced by an effect, not in the query cache. Refuted: The `replied` overlay (web/src/features/workspace/Page.tsx:55-71) is a documented, deliberate bridge ('the next snapshot drops them, but until then they neither count nor come next'), and only the dialog's next-ask choice depends on it. The finding's claim that other consumers show the answered ask 'until the next poll' is wrong: every panel action invalidates snapshotQuery on settle (packages/api/src/panel/actions.ts:28-32), so they refetch immediately. Moving the overlay into an optimistic setQueryData would change shared-cache behaviour, so it is not a pure refactor. The leftover cost is one small set-state-in-effect prune.
- `react-core-1` — web/src: features/shell/Shell.tsx:38; features/notify/useCountdown.ts:40,44; features/notify/NotifyShell.tsx:44; featur…: RC-07 exhaustive-deps silenced (18 suppressions). Refuted: The count is right: there are 18 suppressions outside stories and components/ui, for example Shell.tsx:38, useCountdown.ts:40,44 and Composer.tsx:248. But each one has a specific reason comment, and most are effects re-run on a trigger so they can re-measure the DOM (measureLog.ts:54, DockTabs.tsx:68, useGrowingBox.ts:14), which useEffectEvent does not replace. useCountdown.ts:37 already uses useEffectEvent for the callback, and `restart` (lines 40-44) is a real trigger. That fits the counter-signal: a documented, deliberate choice made per site, not a defect. Shell.tsx:38 could use a key instead, but that alone is minor.
- `state-daemon-3` — crates/overlord/src/catalog.rs :: CACHE, load_with (lines 134, 160-188): Convenience cache as a mutable global. Refuted: `CACHE` (catalog.rs:134) is keyed on (models.yml path, mtime, size, omp program), and the doc at catalog.rs:136-139 documents the 30 s cache. The cache only short-circuits an injected `exec` when all four parts of the key are identical, and tests use their own temp-dir paths. catalog/tests.rs:335-348 in fact exercise the caching and the key scoping deliberately. The claimed defeat of exec injection does not show up in practice, and the remaining concern is a documented design choice.
- `state-orch-2` — crates/overlord/src/swarm/worktree.rs: static REPO_LOCKS (lines 35-36), fn repo_lock (38-42): Mutable global (process-wide lock registry). Refuted: crates/overlord/src/swarm/worktree.rs:32-42 documents REPO_LOCKS as one lock per physical repository path, serializing writes to a shared clone's .git/config. That lock has to be process-wide. Moving it into each Swarm would let two Swarm instances touching the same clone race again and bring back git's `could not lock config file`, so the proposed refactor would weaken correctness. The map gains one small entry per distinct repository, which is negligible. Its callers (lines 362, 610, 642) are in worktree setup, close to the session-spawn area deferred to sec-session-isolation.
- `state-orch-3` — crates/overlord/src/cli/mod.rs: Ctx.db (line 101), Ctx::db (238-240), Ctx::take_db (243-245): Overly broad scope / temporally-coupled context state. Refuted: crates/overlord/src/cli/mod.rs:243-245 documents take_db as moving the db out for a handler that holds it itself. All 17 non-test call sites take it once at the start of the handler, for example cli/config.rs:29 and Keyed::of at cli/mod.rs:292, and none calls ctx.db() afterwards. A test at mod.rs:1160 pins the error message for a missing db. Nothing shows a latent bug, and the suggested restructuring would touch 15+ files for little gain.
- `state-rustlib-2` — crates/overlord-core/src/http.rs :: HttpRoutes { table: Arc<Mutex<RouteTable>> } (l.70-115), HttpRoutes::serve (l.107-1…: Shared mutable state hidden inside a value type. Refuted: crates/overlord-core/src/http.rs:66-67 documents the sharing on purpose: one table is shared by every clone of an Env, so a fake started after a test built its environment still answers that environment's requests. `serve` (l.106-110) is an extension point in active use by more than 3 independent consumers: overlord-testkit fake_anthropic and fake_vigie, mcp_auth/login.rs tests, mimic node_keys tests, and tests/api_cli.rs, hindsight.rs and in_process.rs. This is a deliberate test seam, not hidden state.
- `state-web-4` — web/src/features/chat/navigator/Minimap.tsx::useColours (lines ~162-174): Theme colours mirrored into component state via MutationObserver instead of the existing theme store. Refuted: Minimap.tsx:163-174 reads computed CSS variables, which only the DOM can provide, and watches class+style on <html> because applyColourTheme writes theme properties as inline styles there; the cited --nav-reserve write (Navigator.tsx:245) targets the `.reading` element, not documentElement, so that impact claim is wrong. The initial state is correct, so there is no stale first render.
- `state-web-5` — web/src/features/auth/Gate.tsx::handoff (line 36) and its effect: Mutable module-level flag shared between component instances through effect cleanup. Refuted: Gate.tsx:36 `handoff` is a deliberate, documented design (comment at lines 33-35 and 72) for keeping focus across card swaps between sibling Gate instances, which no single parent owns; the microtask reset bounds the leak. This is a documented design choice, not a defect.
- `state-web-7` — web/src/features/workspace/Page.tsx lines ~61-69 (`replied` state): Local copy of server ask ids pruned by an Effect against the query data. Refuted: workspace/Page.tsx:55-61 already derives `waiting` during render by filtering `replied`; the effect at lines 62-71 only prunes ids absent from `asks`, and filtering by an id no longer in the queue has no visible effect. It returns the same array when nothing changes, so there is no inconsistent visible state. The proposed refactor is what the code already does.
- `web-platform-2` — web/src/features/sessions/LinksCell.tsx:38-46 (chip.url), web/src/features/chat/TicketCard.tsx:89 (pr.url), web/src/fea…: External hrefs from API data bypass the URL allow-list the Markdown renderer applies (rule 19). Refuted: These hrefs do not take unchecked arbitrary input. Pin links (Note.tsx:285) are already restricted to ^https?:// by the server (crates/overlord/src/pins.rs:486-549). The other links are GitHub PR URLs, Slack permalinks and calendar event links supplied by overlordd from trusted providers. React 19 already neutralizes javascript: hrefs, and browsers block top-level data: navigation. What remains is a speculative inconsistency, not a demonstrated defect.
