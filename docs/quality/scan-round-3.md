# Code quality scan — round 3

**Config**: target=`crates/*/src`, `web/src` on main 2de1ea6 (rounds 1 and 2 merged: #151, #152, #158, #159; the round-2 guard tickets #154–#157 merged) · depth=thorough · focus=all · stack=react (react-core, react-architecture, react-tooling, web-platform) for `web/src`; no pack for Rust (generic categories) · find-model=`mimic/auto:medium` (34 reviewers: 6 generic categories × 5 slices `rustlib`/`orch`/`daemon`/`api`/`web`, plus 4 React and web-platform lenses) · check-model=`mimic/auto:high` scout (40 checkers, batches of ≤7) · exclude=generated (`routeTree.gen.ts`, `api/schema.rs`, `packages/api`, `openapi.json`, `tokens.css`), vendored, build outputs, lockfiles, test code (read as evidence only), frozen migration steps, files other tickets held (coordinator FrazzledSchrodinger)

**Summary**: 172 findings confirmed (1 high / 39 medium / 132 low), 8 refuted in verification. No Critical finding.

**High finding**: `r3-design-rustlib-1`, which the checker rated medium. The integrator traced it to a guard bypass: `programs.rs:786 option_value` returns the first `-c`/`--command`/`--run`, while runuser (util-linux `su-common.c:1100`, `command = optarg`) and nix-shell (`nix-build.cc:244`) run the last. So `nix-shell --run true --run 'gh pr merge 1'` passes the guard and runs the merge. As a security behaviour bug it is not fixed in a behaviour-preserving round. It went to the ticket `guard-alias-records-push`, together with `r3-state-rustlib-1` (defining a git alias spends a push yes), and round 4 re-scans after it merges. The behaviour bugs rated low went to `quality-r3-minor-bugs`.

**Fixed in this round's pull requests**: 103 fixed, 23 partly fixed, 6 handed to their own tickets, 36 deferred (files another ticket held during the scan, or frozen migration code), 4 declined (the fix would change behaviour, or the gain does not pay for the churn).

**Behaviour**: every change keeps behaviour. One edge is worth naming: `api/routes/reads.rs` now drops a session that is no longer running from its conversation cache, which changes only cache hits, never an output (`r3-state-api-3`).

**Coverage**: each reviewer had a request budget, so slices were covered by targeted reads of their largest and most-connected files plus pattern searches, not a line-by-line read.

## Ranked findings

| rank | priority | severity | category | location | pattern | status |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 90 | high | Design principle adherence | crates/overlord-core/src/guard/argv.rs::option_value (l.80); crates/overlord-core/src/gua… | Duplicated logic (DRY) with drift: two option_value helpers disagreei… (`r3-design-rustlib-1`) | ticket: guard-alias-records-push (guard bypass: the guard reads the first -c/--run, runus… |
| 2 | 85 | medium | State management | crates/overlord-core/src/guard/rules/git.rs define_alias (l.590-617, scratch at l.608-611… | Hidden side effect through shared Rc state: git alias definition eval… (`r3-state-rustlib-1`) | ticket: guard-alias-records-push |
| 3 | 60 | medium | Design principle adherence | crates/overlord/src/rpc/supervisor/mod.rs:1597-1627 Supervisor::fresh_session; 1657-1684 … | Duplicated logic (DRY): settled-child precondition copied between fre… (`r3-design-api-2`) | fixed |
| 4 | 55 | medium | Architecture coherence | crates/overlord/src/watcher/store.rs:101,178,188,197,217,298,546,576 (subjects), :437-456… | Leaky abstraction / shotgun surgery: watcher re-reads the subjects (t… (`r3-arch-daemon-2`) | partly fixed: watcher/calibration.rs is not in this package (its two `subjects` reads sta… |
| 5 | 55 | medium | Code clarity | crates/overlord/src/watcher/store.rs:124; titles.rs:86; plugins/shown.rs:17; memory/embed… | Magic strings: on/off switch readers restate the choice list and defa… (`r3-clarity-daemon-3`) | fixed (without the stored.rs helper: stored.rs is off-limits) |
| 6 | 55 | medium | Design principle adherence | crates/overlord/src/swarm/worktree.rs fn git (L52-62) + GIT_TIMEOUT (L21); crates/overlor… | Duplicated logic (DRY) with drift: four local `git -C <dir> <args>` r… (`r3-design-orch-2`) | fixed |
| 7 | 55 | medium | Design principle adherence | crates/overlord-core/src/processes/load.rs::is_assignment (l.19-29); crates/overlord-core… | Duplicated logic (DRY) with drift: shell-assignment predicate still w… (`r3-design-rustlib-3`) | ticket: quality-r3-minor-bugs (unifying the two parsers changes how load.rs reads `A+=1`) |
| 8 | 55 | medium | Design principle adherence | web/src/features/artifacts/kit/bridgeCore.ts (install, l.168-306; readParent l.125; setSc… | Duplicated logic (DRY): two iframe bridge kits (`r3-design-web-1`) | fixed |
| 9 | 55 | medium | State management | crates/overlord-core/src/guard/rules/context.rs Ctx (l.186-223), module doc (l.4-6), deep… | Mixed sharing semantics of per-line state spread across many hand-bui… (`r3-state-rustlib-2`) | partly fixed: scratch() belongs to guard-alias-records-push |
| 10 | 50 | medium | Architecture coherence | crates/overlord/src/api/transcript.rs (Role:60, entries_of:817, blob_dir:545, read_transc… | Inverted layering: daemon subsystems depend on the HTTP layer for ses… (`r3-arch-api-2`) | fixed |
| 11 | 50 | medium | Design principle adherence | web/src/features/chat/UserApprovalCard.tsx (UserApprovalCardView l.21-95, BADGE l.11) and… | Duplicated logic (DRY): two approval cards with the same chrome (`r3-design-web-2`) | fixed |
| 12 | 45 | medium | Architecture coherence | crates/overlord/src/api/auth/audit.rs (AuditEntry, audit, prune, AUDIT_DAYS); importers c… | Inverted layering / misplaced ownership: the overlord-wide action aud… (`r3-arch-api-1`) | fixed |
| 13 | 45 | medium | Architecture coherence | crates/overlord-core/src/guard/mod.rs: module doc l.1-5, Probe::record_protected_push l.2… | Leaky abstraction (partly fixed r2-arch-rustlib-1): a checker documen… (`r3-arch-rustlib-1`) | deferred: guard-secret-scan-base |
| 14 | 45 | medium | Code clarity | crates/overlord/src/store/asks.rs: AskState 40-69, AskKind 74-77, row_of 132-140, AskReco… | Magic strings: asks.state and asks.kind literals inlined in SQL besid… (`r3-clarity-orch-1`) | fixed |
| 15 | 45 | medium | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: launch (l.174-406) | Long function, high cyclomatic complexity, deep nesting (`r3-complex-api-1`) | fixed |
| 16 | 45 | medium | Appropriate complexity | crates/overlord-core/src/guard/shell.rs: Parser::compound (lines 833-945) | High cyclomatic complexity + long function mixing 3 concerns (Parser:… (`r3-complex-rustlib-1`) | fixed |
| 17 | 45 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/git.rs: parse_push_args (837-909); orchestrator_push… | Long flag-parsing if-else chain with index mutation (`r3-complex-rustlib-4`) | declined: a parsed `plain_force` field could turn edge-case refusals into passes; the gua… |
| 18 | 45 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/tools.rs: tool_verdict (145-226) | Long function mixing 4 rule families (tool call rules) (`r3-complex-rustlib-6`) | fixed |
| 19 | 40 | medium | Architecture coherence | crates/overlord/src/api/routes/panel.rs (1688 LOC): char_cells/string_width/fit_cells l.7… | God module: one route file spans six domains plus terminal text layou… (`r3-arch-api-5`) | fixed |
| 20 | 40 | medium | Architecture coherence | crates/overlord/src/watcher/run.rs:23 (use crate::api::transcript::{Role, blob_dir, entri… | Inverted layering: background subsystems depend on the HTTP layer's t… (`r3-arch-daemon-1`) | fixed |
| 21 | 40 | medium | Architecture coherence | web/src/features/dock/Dock.tsx:25-36 (imports brief/Brief, plugins/PluginFrame, prompts/S… | Circular dependencies (feature level): the dock is both the shared co… (`r3-arch-web-1`) | deferred: server-chrome-live-view |
| 22 | 40 | medium | Code clarity | crates/overlord/src/store/task_links.rs: state_word 199-205, state_of 207-215, LinkRow.st… | Magic strings: task_links.state is a five-word column typed as String… (`r3-clarity-orch-2`) | fixed |
| 23 | 40 | medium | Code clarity | crates/overlord/src/merge/slots/rows.rs:384-410 (event_kind), 415-427 (merged_kinds_sql!,… | Magic strings: merge_event kind constants exist but the writers in th… (`r3-clarity-orch-3`) | partly fixed: event(kind: &str) stays a &str until github-app-overlordd frees land.rs/pas… |
| 24 | 40 | medium | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: on_frame (l.799-918) | Long function, deep nesting (5), 5 params (`r3-complex-api-2`) | fixed |
| 25 | 40 | medium | Appropriate complexity | crates/overlord/src/cli/mod.rs: prepare (l.706-810), run_leaf (l.640-702) | Long function with many parameters and branches (`r3-complex-api-4`) | fixed |
| 26 | 40 | medium | Appropriate complexity | crates/overlord/src/supervisor/stagnation.rs check (764-883) and notify_main (729-757) | Long stagnation pass with deep loop-body logic and 8-parameter helper (`r3-complex-daemon-3`) | fixed |
| 27 | 40 | medium | Appropriate complexity | crates/overlord/src/swarm/dispatch.rs: start (lines 513-618) | Long function mixing abstraction levels / high branch count (`r3-complex-orch-1`) | fixed |
| 28 | 40 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/dispatch.rs: dispatch (614-736), run_outer (177-252) | High cyclomatic complexity: dispatch with ~30 sequential early-return… (`r3-complex-rustlib-2`) | partly fixed: dispatch's verdict-order chain kept |
| 29 | 40 | medium | Appropriate complexity | web/src/features/chat/useChipEditor.ts:142-330 useChipEditor | Long hook with many refs/effects and wide return surface (`r3-complex-web-1`) | fixed |
| 30 | 40 | medium | Design principle adherence | crates/overlord/src/omp.rs:318-345 write_if_changed; crates/overlord/src/config/daemon.rs… | Duplicated logic (DRY) with drift: six hand-written temp-file-and-ren… (`r3-design-daemon-1`) | partly fixed: config/daemon.rs write_private is off-limits (held: sec-node-hardening …), … |
| 31 | 40 | medium | Design principle adherence | web/src/features (role="alert" paragraphs): features/inbox/InboxPage.tsx:305, memory/Memo… | Duplicated logic (DRY): inline error line repeated ~30 times (`r3-design-web-4`) | fixed |
| 32 | 40 | medium | State management | crates/overlord/src/isolation/mod.rs: static DAEMON (l.48), daemon_isolation (l.51-56), d… | Mutable globals chained by call order: process-wide OnceLocks whose p… (`r3-state-api-1`) | deferred: sec-node-hardening |
| 33 | 35 | medium | Architecture coherence | crates/overlord-db/src/migrations.rs: step 39 cut via overlord_core::call_markup::{cut,MA… | Leaky abstraction / layering: shipped (frozen) migration steps call l… (`r3-arch-rustlib-2`) | deferred: frozen migration code |
| 34 | 35 | medium | Architecture coherence | web/src/features/dock/DockProvider.tsx:50-57 (DockApi.project, .workspace, .main) and 259… | Leaky abstraction: workspace identity (project, main session, workspa… (`r3-arch-web-2`) | deferred: server-chrome-live-view |
| 35 | 35 | medium | Appropriate complexity | crates/overlord/src/api/routes/mcp.rs: answer (l.129-234), call_tool (l.243-325); api/rou… | Long handler mixing concerns (`r3-complex-api-8`) | partly fixed: plugins.rs plugin_frame left as is (checker: a linear guard sequence, easy … |
| 36 | 35 | medium | Appropriate complexity | crates/overlord/src/daemon/mod.rs serve (lines 503-705) | God startup function: one async fn sequences ~20 unrelated boot conce… (`r3-complex-daemon-1`) | deferred: sec-node-hardening, touch-id-prompt-text |
| 37 | 35 | medium | Design principle adherence | crates/overlord-core/src/guard/mod.rs::Probe (l.208-295) | Interface segregation gap: one 24-method Probe trait mixing git facts… (`r3-design-rustlib-2`) | deferred: guard-secret-scan-base |
| 38 | 30 | medium | Architecture coherence | crates/overlord/src/store/sessions.rs:22-23,701-731,787 (write_main, rename_session_in); … | Layer inversion / bidirectional dependency: the store (persistence) l… (`r3-arch-orch-1`) | deferred: files held by other tickets during the scan |
| 39 | 25 | medium | Design principle adherence | crates/overlord/src/rpc/backend.rs trait Backend (L27-188): node_of, nodes, links, place,… | Interface segregation gap: 30-method Backend trait carries nine node-… (`r3-design-orch-3`) | deferred: sec-node-hardening |
| 40 | 20 | medium | Architecture coherence | crates/overlord/src/api/mod.rs: ApiDeps (l.~107-150, 22 fields), ApiDeps::new (l.~163-227… | Hidden second composition root / God object: the HTTP layer builds an… (`r3-arch-api-3`) | deferred: sec-node-hardening, server-chrome-live-view, touch-id-prompt-text |
| 41 | 55 | low | Code clarity | crates/overlord-core/src/guard/rules/dispatch.rs:534 (format!("alias:{head}")), :559 (for… | Magic strings: stringly-typed namespace keys for the expansion-recurs… (`r3-clarity-rustlib-1`) | fixed |
| 42 | 55 | low | Design principle adherence | crates/overlord/src/rpc/supervisor/mod.rs:395 fn lock<T>; crates/overlord/src/isolation/s… | Duplicated logic (DRY): crate::locks::lock bypassed in the newly free… (`r3-design-api-1`) | fixed (api/mod.rs skipped: off-limits, server-chrome-live-view) |
| 43 | 55 | low | react-core | web/src/features/settings/roles/PartHistory.tsx SavedAt (lines ~85-92) | RC-01 impure render: Date.now() read in a component body where the sh… (`r3-react-core-1`) | ticket: quality-r3-minor-bugs (fix changes behaviour: the label starts ticking) |
| 44 | 50 | low | Design principle adherence | crates/overlord/src/rpc/supervisor/tmpdir.rs:37-48 encoded; crates/overlord/src/isolation… | Duplicated logic (DRY): session-name percent-encoding implemented twi… (`r3-design-api-4`) | fixed |
| 45 | 50 | low | Design principle adherence | crates/overlord/src/cli/mod.rs:285-305 pub(crate) struct Keyed + Keyed::of/db; crates/ove… | Duplicated logic (DRY): Keyed construction repeated across CLI modules (`r3-design-api-5`) | fixed |
| 46 | 45 | low | Architecture coherence | web/src/features/artifacts/useScheme.ts (useScheme) imported by features/plugins/PluginFr… | Circular dependency artifacts<->plugins through misplaced shared piec… (`r3-arch-web-4`) | fixed |
| 47 | 45 | low | Architecture coherence | web/src/features/asks/AskControl.tsx:17 (imports ChatImage from features/chat/ChatImage, … | Circular dependency asks<->chat through a chat-owned picture component (`r3-arch-web-5`) | fixed |
| 48 | 45 | low | Code clarity | crates/overlord/src/guard/host.rs:340 protected_push(key,repo,branch)->bool, 351 renumber… | Misleading names: inherent methods shadow Probe trait methods of the … (`r3-clarity-api-2`) | fixed |
| 49 | 45 | low | Code clarity | crates/overlord-core/src/exec.rs:226-231 Ran::program_missing vs 334-347 spawn_error | Magic strings: 'program missing' read back by matching error-message … (`r3-clarity-rustlib-6`) | fixed |
| 50 | 45 | low | Dead code | crates/overlord/src/swarm/alerts.rs current_alerts (l.626-638) | Constant-valued parameter: `record: bool` is false at every call site… (`r3-dead-orch-2`) | partly fixed: current_alerts itself stays (#[cfg(test)]) because tests/passes.rs (held: g… |
| 51 | 45 | low | Dead code | crates/overlord/src/swarm/alerts.rs open_alerts (l.199-221) | Constant-valued parameter: `slug: Option<&str>` is None at every call… (`r3-dead-orch-3`) | fixed |
| 52 | 45 | low | Design principle adherence | crates/overlord/src/swarm/hung.rs fn seconds (L79-81); crates/overlord/src/swarm/reconcil… | Duplicated logic (DRY): the same 'stored seconds setting as f64' help… (`r3-design-orch-1`) | fixed |
| 53 | 45 | low | react-architecture | web/src/routes/__root.tsx:27-31 (Root, `vocab` useQuery); web/src/features/artifacts/Arti… | Rule 3: a resource that has a query-options factory (vocabQuery) is r… (`r3-react-arch-1`) | fixed |
| 54 | 40 | low | Architecture coherence | crates/overlord/src/rpc/supervisor/trim.rs (whole module); swarm/retire_on_close.rs:25,12… | Misplaced module: a pure filesystem utility nested in rpc::supervisor… (`r3-arch-orch-4`) | fixed |
| 55 | 40 | low | Architecture coherence | crates/overlord-core/src/exec.rs: FakeExec l.700-~760; crates/overlord-core/src/lib.rs: p… | Test double shipped in the production library (re-report, round-1 arc… (`r3-arch-rustlib-4`) | fixed |
| 56 | 40 | low | Architecture coherence | web/src/features/auth/Gate.tsx:13 (imports BrandMark, PRODUCT_NAME from features/shell/Br… | Circular dependency auth<->shell: shared gate frame and brand mark ea… (`r3-arch-web-6`) | fixed |
| 57 | 40 | low | Code clarity | crates/overlord-core/src/guard/rules/git.rs:362-422 git_handed (`let c = Ctx { cwd: cwd.c… | Cryptic names: one-letter `c` context beside `ctx` in the same functi… (`r3-clarity-rustlib-4`) | fixed |
| 58 | 40 | low | Code clarity | web/src/features/chat/Cited.tsx:31 (FLASH_HOLD_MS), :51-52 (showCited); web/src/features/… | Magic number / string repeated: the row-flash hold time and its data … (`r3-clarity-web-2`) | fixed |
| 59 | 40 | low | Dead code | crates/overlord/src/merge/slots/rows.rs Slot.phase_ts (l.152), loaded at l.205/252; write… | Write-only field and column: Slot.phase_ts is set on every state chan… (`r3-dead-orch-1`) | fixed |
| 60 | 40 | low | Dead code | crates/overlord/src/store/task_links.rs link_of_task_pr (l.514-527) | Production pub item referenced only from a #[cfg(test)] module (not i… (`r3-dead-orch-5`) | fixed |
| 61 | 40 | low | Dead code and unused artifacts | web/src/features/settings/PartList.tsx: PartList `nested` (lines 7, 14, 19, 23) | Unused parameter carrying a dead branch: optional prop no caller pass… (`r3-dead-web-2`) | fixed |
| 62 | 40 | low | Design principle adherence | crates/overlord/src/swarm/hung.rs trait HungOps (L249-256), impl for SwarmHung (L508-515)… | Duplicated logic (DRY): HungOps and FallbackOps re-declare the same p… (`r3-design-orch-4`) | fixed |
| 63 | 40 | low | react-tooling | web/src/features/inbox/TodoPanel.tsx: TodoPanel props `panelRef` (l.54, 63) and `ref` use… | Rule 9 (React 19 ref typing): a `panelRef` prop named to dodge `ref`,… (`r3-react-tooling-1`) | fixed |
| 64 | 40 | low | State management | web/src/features/plugins/PluginFrame.tsx Screen: subscribed (line 193), follows (201-208)… | Overly broad scope: per-document bridge state (topic subscriptions, f… (`r3-state-web-1`) | ticket: quality-r3-minor-bugs (behaviour bug) |
| 65 | 38 | low | Dead code and unused artifacts | web/src/features/sessions/StatusBadge.tsx: StatusBadge `wordy` (lines 37, 43, 49, 62, 74) | Optional prop and branches reached only by a test (round-1 dead-web-3… (`r3-dead-web-3`) | fixed |
| 66 | 35 | low | Architecture coherence | crates/overlord/src/api/files.rs: FileError (l.61-92), image_roots (l.118), under (l.183)… | Leaky abstraction: host-file access policy coupled to HTTP status cod… (`r3-arch-api-4`) | partly fixed: doc_path still repeats the root filter |
| 67 | 35 | low | Code clarity | crates/overlord/src/api/routes/plugin_v1.rs:292-1207 (18 `extensions(("x-overlord-permiss… | Magic strings: plugin permission names typed twice, once as a free li… (`r3-clarity-api-3`) | fixed |
| 68 | 35 | low | Code clarity | crates/overlord/src/reviewer/requests.rs: RequestState (21-38); SQL at 158, 366, 379, 392… | Magic strings: review request states spelled as SQL literals beside t… (`r3-clarity-daemon-6`) | fixed |
| 69 | 35 | low | Code clarity | crates/overlord-core/src/guard/rules/dispatch.rs:523-533 expand_definition, 582-594 dispa… | Misleading types: Option<Option<_>> tri-states encoding JavaScript's … (`r3-clarity-rustlib-2`) | fixed |
| 70 | 35 | low | Code clarity | crates/overlord-core/src/exec.rs:229 (program_missing), 322-325 (cannot_start: Ran::code(… | Magic number and misleading name: exit code 127 as an unnamed literal… (`r3-clarity-rustlib-7`) | fixed (constant named only) |
| 71 | 35 | low | Code clarity | web/src/features/chat/Transcript.tsx:205, 338-339, 368-369; web/src/features/chat/navigat… | Magic string repeated across modules: the navigator anchor attribute (`r3-clarity-web-3`) | fixed |
| 72 | 35 | low | Appropriate complexity | crates/overlord/src/guard/session.rs: reason (l.268-373) | Long match function with per-variant text (`r3-complex-api-6`) | fixed |
| 73 | 35 | low | Dead code | crates/overlord/src/merge/slots/rows.rs MERGED_KINDS_SQL (l.422-423), event_kind::SETTLED… | Exported constants with no production reader (kept only for a consist… (`r3-dead-orch-6`) | fixed |
| 74 | 35 | low | Design principle adherence | crates/overlord/src/api/routes/commands.rs:49-52 session_of | Unnecessary indirection (KISS): one-line wrapper that also shadows tw… (`r3-design-api-6`) | fixed |
| 75 | 35 | low | Design principle adherence | crates/overlord/src/merge/train/rows.rs Member::label/name/train_name (L29-48) vs merge/s… | Duplicated logic (DRY): slot and train display names re-derived on tr… (`r3-design-orch-5`) | fixed |
| 76 | 35 | low | Design principle adherence | crates/overlord/src/swarm/restart.rs fn recorded_main (L28-37, used L45, L117); crates/ov… | Duplicated logic (DRY): main-session name lookup written as raw SQL i… (`r3-design-orch-6`) | fixed |
| 77 | 30 | low | Architecture coherence | crates/overlord/src/session_host.rs: RpcHost::is_main (l.361-376), RpcHost::new db field … | Leaky abstraction: sessions table queried by raw SQL outside store::s… (`r3-arch-api-6`) | fixed |
| 78 | 30 | low | Architecture coherence | crates/overlord-core/src/citation.rs (whole module, l.1-2 doc; MESSAGE_SOURCES l.5, citat… | Misplaced module: a shared-core module whose only consumer is one fro… (`r3-arch-rustlib-3`) | fixed |
| 79 | 30 | low | Architecture coherence | web/src/features/workspace/Page.tsx: WorkspacePage (24-98); importers: brief/Brief.tsx:12… | Shared page scaffolding owned by a feature (`r3-arch-web-3`) | fixed |
| 80 | 30 | low | Code clarity | crates/overlord/src/api/routes/panel.rs:279,1596,1645; api/routes/reads.rs:498,540; api/r… | Magic numbers: seconds-to-milliseconds and seconds-per-day factors in… (`r3-clarity-api-4`) | partly fixed: cli/jobs.rs, guard/host.rs (R3FixSupervisor) and merge/post_merge.rs (off-l… |
| 81 | 30 | low | Code clarity | crates/overlord/src/watcher/store.rs: due (209-249); caller watcher/loop_.rs:112-115 | Misleading name: query-sounding `due` claims rows, returning an anony… (`r3-clarity-daemon-7`) | fixed |
| 82 | 30 | low | Code clarity | web/src/components/cite/geometry.ts:12 (clamp); web/src/features/artifacts/ArtifactCite.t… | Magic numbers: the cite frame's edge margin repeated as a bare 16/8 (`r3-clarity-web-4`) | fixed |
| 83 | 30 | low | Code clarity | web/src/features/sessions/TicketHistory.tsx:586 (layout effect), :615 and :618 (onScroll) | Magic numbers: scroll thresholds in the ticket history repeated unnam… (`r3-clarity-web-5`) | fixed |
| 84 | 30 | low | Code clarity | web/src/features/chat/TaskText.tsx:9 (export TaskChip) | File name does not match its export (`r3-clarity-web-7`) | fixed |
| 85 | 30 | low | Appropriate complexity | crates/overlord/src/rpc/supervisor/child.rs: wire (l.410) and its call in launch (l.386);… | High parameter count (data clump) (`r3-complex-api-3`) | partly fixed: isolation/spawner.rs `spawn` (10 params) not changed |
| 86 | 30 | low | Appropriate complexity | crates/overlord/src/api/routes/panel.rs: char_cells (l.78-141) | Branch chain used as data table (`r3-complex-api-10`) | fixed |
| 87 | 30 | low | Appropriate complexity | web/src/features/table/rows.tsx:147-303 BodyRow | Long component with dense conditional styling and event logic (`r3-complex-web-2`) | fixed |
| 88 | 30 | low | Appropriate complexity | web/src/features/settings/roles/PartEditor.tsx (867 lines): RuleRow 465-591 (126), BlockF… | Very long file of rule-editing components (`r3-complex-web-11`) | fixed |
| 89 | 30 | low | Dead code | crates/overlord/src/isolation/client.rs SpawnerClient::socket (l.70-72) | Unreferenced method (no caller anywhere) (`r3-dead-api-1`) | fixed |
| 90 | 30 | low | Dead code | crates/overlord/src/api/dismissals.rs write_dismissed (l.38-42) | Unreferenced export (test-only function left ungated) (`r3-dead-api-2`) | fixed |
| 91 | 30 | low | Dead code and unused artifacts | crates/overlord/src/mimic/config.rs:25-26 SETUP_DEFAULT_URL | Unreferenced export (`r3-dead-daemon-1`) | fixed |
| 92 | 30 | low | Dead code and unused artifacts | crates/overlord/src/mimic/models_yml.rs:128-129 read_listed | Production function used only by tests (`r3-dead-daemon-3`) | fixed |
| 93 | 30 | low | Design principle adherence | crates/overlord/src/sweeper/broadcast.rs:135,180; crates/overlord/src/omp.rs:230,237; cra… | Duplicated logic (DRY): inline poison-tolerant locking still bypasses… (`r3-design-daemon-3`) | partly fixed: config/daemon.rs:207 is off-limits, deferred: sec-node-hardening |
| 94 | 30 | low | Design principle adherence | crates/overlord-db/src/ids.rs::IdTable (l.43), NearTable (l.57), find_id/require_id | Speculative generality (YAGNI): one-variant table enum wrapped by a s… (`r3-design-rustlib-8`) | fixed |
| 95 | 30 | low | Design principle adherence | web/src/features/memory/MemoryPage.tsx:45-46 (TAP), features/settings/Row.tsx:75, feature… | Duplicated logic (DRY): coarse-pointer hit-area class string copied p… (`r3-design-web-5`) | partly fixed: shared recipe done; AskChip (-inset-y-2.5) and pickers.tsx (centred) are di… |
| 96 | 30 | low | Design principle adherence | web/src/features/settings/MarketplacesPane.tsx:36, settings/McpServers.tsx:227, settings/… | Duplicated logic (DRY): repeated settings list-row class (`r3-design-web-6`) | fixed |
| 97 | 30 | low | Design principle adherence | web/src/components/ImageViewer.tsx: download (l.84-93) and web/src/features/theme/ThemeSe… | Duplicated logic (DRY): save-blob-as-file helper written twice (`r3-design-web-7`) | ticket: quality-r3-minor-bugs (the shared helper would change when ThemeSection revokes i… |
| 98 | 30 | low | State management | crates/overlord/src/api/routes/reads.rs: ReadsSeams.conversations (l.41), conversation_id… | Per-session in-memory cache never pruned (`r3-state-api-3`) | fixed |
| 99 | 30 | low | State management | crates/overlord/src/config/settings.rs :: static SLOTS, register_slot, slot, slots (l.82-… | Singleton with mutable state / hidden side effect (re-report of round… (`r3-state-daemon-1`) | deferred: server-chrome-live-view |
| 100 | 30 | low | State management | crates/overlord/src/swarm/restart.rs::recorded_main (l.28-37); crates/overlord/src/swarm/… | Overly broad scope: private helpers take the whole Swarm dependency b… (`r3-state-orch-1`) | fixed |
| 101 | 30 | low | State management | crates/overlord-core/src/guard/shell.rs thread_local BUDGET (l.249-252), parse (l.282-332… | Thread-local budget silently changes a public function's behaviour an… (`r3-state-rustlib-3`) | partly fixed: tick/clock/deeper/room still read the thread-local |
| 102 | 28 | low | Dead code | crates/overlord/src/api/events.rs encode_event_id (l.69-72) | Unreferenced export (test-only wrapper) (`r3-dead-api-3`) | fixed |
| 103 | 28 | low | Dead code and unused artifacts | crates/overlord/src/supervisor/tickets.rs:49-71 IDLE_NUDGE, NUDGE_WINDOW, MAIN_WAIT_REMIN… | Test-only constants compiled into production (`r3-dead-daemon-4`) | fixed |
| 104 | 28 | low | State management | crates/overlord/src/catalog.rs :: static CACHE (l.135), load_with (l.145-189) | Process-wide convenience cache that short-circuits an injected depend… (`r3-state-daemon-3`) | partly fixed: the process-wide cache stays for `load` (moving it to the composition root … |
| 105 | 25 | low | Architecture coherence | crates/overlord/src/rpc/backend.rs:23 (pub type BoxFuture); swarm/tickets.rs:16 (HookFutu… | Misplaced shared type: crate-wide future alias owned by the rpc backe… (`r3-arch-orch-3`) | deferred: files held by other tickets during the scan |
| 106 | 25 | low | Architecture coherence | crates/overlord-core/src/lib.rs module list: ticket_card.rs (sole consumer overlord/src/a… | Low cohesion of the shared core crate: single-consumer daemon helpers… (`r3-arch-rustlib-5`) | fixed |
| 107 | 25 | low | Code clarity | crates/overlord/src/guard/host.rs:340-360 (HostProbe::protected_push, renumber_push), :53… | Misleading names: inverted-sense boolean predicates in the push gate (`r3-clarity-api-1`) | deferred: guard-secret-scan-base |
| 108 | 25 | low | Code clarity | cli/api.rs:60, cli/github.rs:34, cli/lavish.rs:134, cli/mcp_auth.rs:35, guard/host.rs:309… | Magic numbers: HTTP success range and process exit codes as bare lite… (`r3-clarity-api-5`) | fixed |
| 109 | 25 | low | Code clarity | crates/overlord-core/src/guard/mod.rs:13-16,124,134,303,314; guard/rules/context.rs:4-10,… | Misleading docs: items defined by their removed TypeScript ancestor a… (`r3-clarity-rustlib-3`) | partly fixed: guard/mod.rs deferred (guard-secret-scan-base) |
| 110 | 25 | low | Code clarity | web/src/features/sessions/ (TicketsPage.tsx:35-45 TicketsPage, TicketPanel.tsx:259, TaskM… | Inconsistent terminology: one work item is 'task', 'ticket' and 'subj… (`r3-clarity-web-1`) | partly fixed: TicketPanel local `s`→`ticket` done; `task` props of TaskLink/TaskChip are … |
| 111 | 25 | low | Code clarity | web/src/features/usage/ForecastPlot.tsx:93-99 (Axes) | Magic numbers in chart layout logic (`r3-clarity-web-6`) | fixed |
| 112 | 25 | low | Appropriate complexity | crates/overlord/src/watcher/store.rs record_success (269-356) | Per-line SQL state machine inside a transaction (read-modify-write wi… (`r3-complex-daemon-6`) | fixed |
| 113 | 25 | low | Appropriate complexity | crates/overlord/src/watch429/pass.rs mac_read (167-248) | Deeply nested match returning triplicated tuples with cursor writes (`r3-complex-daemon-9`) | partly fixed: the failure count stays f64 (an integer count would read a hand-written fra… |
| 114 | 25 | low | Appropriate complexity | crates/overlord/src/sweeper/pass.rs sweeper_pass (103-180) | Sequential function with nested block-expression tuple destructuring … (`r3-complex-daemon-10`) | fixed |
| 115 | 25 | low | Appropriate complexity | crates/overlord/src/config/settings.rs static_write (510), set_setting (609), plan_set (6… | Repeated 7-parameter signatures along one call chain (`r3-complex-daemon-12`) | deferred: server-chrome-live-view |
| 116 | 25 | low | Appropriate complexity | crates/overlord-core/src/ticket_history.rs: slot_event_entry (289-368), merge_event_entry… | High parameter count, positional args of same type (`r3-complex-rustlib-5`) | partly fixed |
| 117 | 25 | low | Appropriate complexity | crates/overlord-core/src/guard/shell.rs: Parser::pieces (1078-1167), nesting (478-556), p… | Long function with early-continue state machine (`r3-complex-rustlib-8`) | partly fixed: param and nesting left |
| 118 | 25 | low | Appropriate complexity | web/src/features/sessions/TaskMenu.tsx:54-250 TaskMenu | Long component with repeated inline menu construction (`r3-complex-web-5`) | fixed |
| 119 | 25 | low | Appropriate complexity | web/src/features/artifacts/kit/bridgeCore.ts:168-307 install; web/src/features/plugins/ki… | Long closure-based installer with mutable shared state (`r3-complex-web-8`) | fixed |
| 120 | 25 | low | Dead code | crates/overlord/src/cli/mod.rs Registry::paths (l.534-540) and its helper collect_paths | Unreferenced export (test-only method) (`r3-dead-api-4`) | fixed |
| 121 | 25 | low | Design principle adherence | crates/overlord/src/api/routes/skills.rs:19-30 SkillsSeams; api/routes/plugins.rs:36-47 P… | Duplicated logic (DRY): two pairs of identical route seams for one de… (`r3-design-api-3`) | deferred: server-chrome-live-view |
| 122 | 25 | low | Design principle adherence | web/src/components/ui/kbd.tsx (Kbd, l.3) vs web/src/features/chat/ComposerHint.tsx (Kbd, … | Duplicated logic (DRY): two Kbd components plus raw <kbd> elements (`r3-design-web-3`) | partly fixed: the raw `<kbd>` in AskDialog/AskCard's Send button kept (declined: behaviou… |
| 123 | 25 | low | Design principle adherence | web/src/features/inbox/followups.tsx (761 lines: FollowupList l.85, FollowupItem, Followu… | SRP: feature files mixing list, menu, dialog and body rendering (`r3-design-web-8`) | fixed |
| 124 | 25 | low | State management | crates/overlord/src/omp.rs :: static READY, ready, refresh_readiness (l.224-246); crates/… | Mutable global read through a no-parameter function, bypassing an exi… (`r3-state-daemon-2`) | deferred: server-chrome-live-view |
| 125 | 25 | low | State management | web/src/lib/keys.ts:34-52 (singleKeys, subscribeSingleKeys, useSingleKeys); packages/core… | Mutable globals: a localStorage setting store kept outside the shared… (`r3-state-web-2`) | fixed |
| 126 | 22 | low | Architecture coherence | crates/overlord/src/lavish/capability.rs:13-14 (use crate::api::auth::base64url; use crat… | Circular dependency api <-> lavish through auth internals (`r3-arch-daemon-3`) | partly fixed: live_session via re-export; lavish::service keeps ApiError |
| 127 | 22 | low | Code clarity | crates/overlord/src/config/stored.rs: STUCK_SETTING (146, 'supervisor.stuck-minutes'), ST… | Inconsistent terminology: stall / hung / stuck / stagnant name differ… (`r3-clarity-daemon-2`) | deferred: files held by other tickets during the scan |
| 128 | 22 | low | Code clarity | crates/overlord/src/merge/policy.rs:30 (is_name) and 34-45 vs 87-97 (parse_accounts / git… | Same function name, different concepts: two private `is_name` validat… (`r3-clarity-orch-6`) | fixed |
| 129 | 20 | low | Architecture coherence | crates/overlord/src/plugins/mod.rs:28,41,53 (lavish::capability::Capabilities<PluginGrant… | Shared infrastructure owned by a feature module (plugins depends on l… (`r3-arch-daemon-4`) | fixed |
| 130 | 20 | low | Architecture coherence | crates/overlord/src/merge/ci.rs:174-181 (record_override); merge/repo_moves.rs:71-84,141 … | Leaky ownership: merge_slot rows written outside merge/slots, the mod… (`r3-arch-orch-5`) | deferred: ci-own-runners |
| 131 | 20 | low | Code clarity | crates/overlord/src/config/stored.rs: TICKET_TTL_SETTING (167), TICKET_TTL_MINUTES/MIN/MA… | Inconsistent terminology: merge-call TTL constants named 'ticket' (`r3-clarity-daemon-1`) | deferred: server-chrome-live-view, ci-own-runners |
| 132 | 20 | low | Code clarity | crates/overlord/src/merge/slots/calls.rs:78,369; merge/slots/queries.rs:17,41,98,108,234;… | Magic strings: single merge_slot state literals in SQL beside SlotSta… (`r3-clarity-orch-4`) | partly fixed: the predicates spliced into concat! macros (queries.rs settled_slot_sql!, l… |
| 133 | 20 | low | Appropriate complexity | crates/overlord/src/rpc/supervisor/hibernate.rs: hibernate (l.184-303); rpc/supervisor/mo… | Long functions with nested async/lock blocks (`r3-complex-api-7`) | partly fixed: mod.rs `load_stored`/`watch` and child.rs `handshake_steps`/`exited` left |
| 134 | 20 | low | Appropriate complexity | crates/overlord/src/api/transcript.rs: entries_of (l.817-895), assistant_entries (l.724-7… | Deep nesting / branchy transcript mapping (`r3-complex-api-9`) | fixed (entries_of, omp_labels); drawn_tree partly |
| 135 | 20 | low | Appropriate complexity | crates/overlord/src/config/settings.rs settings (lines 230-402) | Very long function that is a flat accumulation of ~120 `rows.push`/in… (`r3-complex-daemon-2`) | deferred: server-chrome-live-view |
| 136 | 20 | low | Appropriate complexity | crates/overlord/src/doctor/fix.rs install_npm (108-202), also install_app (315-386), inst… | Long procedural installer with nested early-exit and 12 distinct erro… (`r3-complex-daemon-5`) | deferred: github-app-overlordd |
| 137 | 20 | low | Appropriate complexity | crates/overlord/src/mcp_auth/omp_mcp.rs start_login (378-473) | Large process-spawning function with inline stdin protocol, two neste… (`r3-complex-daemon-7`) | fixed |
| 138 | 20 | low | Appropriate complexity | crates/overlord/src/ci_main/pass.rs ci_main (467-560) | Function threading a mutable state through repeated early-return bloc… (`r3-complex-daemon-8`) | deferred: github-app-overlordd |
| 139 | 20 | low | Appropriate complexity | crates/overlord/src/swarm/dispatch.rs: dispatch_assigned (307-377), dispatch_to, start, s… | Parameter list with data clumps (7 params, parallel Placed/Prepared s… (`r3-complex-orch-2`) | fixed |
| 140 | 20 | low | Appropriate complexity | crates/overlord-core/src/prompt_layer.rs: apply (212-283) | Long function building a layered document with repeated placement log… (`r3-complex-rustlib-9`) | fixed |
| 141 | 20 | low | Appropriate complexity | web/src/features/settings/roles/RoleStack.tsx:68-228 StackRow | Long component, many branches (`r3-complex-web-3`) | fixed |
| 142 | 20 | low | Appropriate complexity | web/src/features/settings/McpServers.tsx:311-499 AddServerDialog | Very long dialog component (`r3-complex-web-4`) | fixed |
| 143 | 20 | low | Appropriate complexity | web/src/features/memory/MemoryPage.tsx:312-490 MemoryPage | Large page component aggregating many concerns (`r3-complex-web-6`) | fixed |
| 144 | 20 | low | Dead code | crates/overlord/src/merge/slots/notices.rs tell_slots_moved (l.73-78, forwarded at l.92) | Constant-valued parameter: `sender: Option<&str>` is None at every ca… (`r3-dead-orch-4`) | deferred: github-app-overlordd |
| 145 | 20 | low | Design principle adherence | crates/overlord/src/lavish/proxy.rs:31-48 status, apply, 202 kit; crates/overlord/src/plu… | Duplicated logic (DRY): two capability-URL frame proxies re-implement… (`r3-design-daemon-4`) | fixed |
| 146 | 20 | low | Design principle adherence | crates/overlord-core/src/clean.rs::transform_in_find (l.410-427); crates/overlord-core/sr… | Duplicated logic (DRY): find -exec/-execdir/-ok/-okdir body extractio… (`r3-design-rustlib-4`) | fixed |
| 147 | 20 | low | react-tooling | web/src/features/reading/ReadingSection.tsx: the generic choice row's RadioGroup `onValue… | Rule 5 (type escape hatch): an unchecked `as V` cast from the Base UI… (`r3-react-tooling-2`) | fixed |
| 148 | 20 | low | State management | crates/overlord/src/api/mod.rs: Seams (l.76-88, documented 'Each route group's test doubl… | Long-lived runtime caches stored in the test-seam struct; three conve… (`r3-state-api-2`) | deferred: server-chrome-live-view |
| 149 | 18 | low | Appropriate complexity | crates/overlord/src/swarm/rebrief.rs: deliver_brief (266-346) | Long function with deep early-return nesting (`r3-complex-orch-3`) | fixed |
| 150 | 18 | low | Appropriate complexity | crates/overlord/src/swarm/sessions_life.rs: launch_main (223-) | High parameter count suppressed by allow(too_many_arguments) (`r3-complex-orch-4`) | fixed |
| 151 | 18 | low | Design principle adherence | crates/overlord-core/src/json.rs::is_js_space (l.68-81); crates/overlord-core/src/redact.… | Duplicated logic (DRY): JS whitespace set encoded twice, the regex fo… (`r3-design-rustlib-6`) | fixed |
| 152 | 15 | low | Architecture coherence | crates/overlord/src/store/task_links.rs:246-247 (pub use crate::merge::slots::prs_of_tick… | Compatibility re-export alias: a merge::slots function re-exported fr… (`r3-arch-orch-2`) | deferred: github-app-overlordd |
| 153 | 15 | low | Code clarity | crates/overlord/src/config/stored.rs:284-299 | Misleading doc: orphaned doc comment merged into another constant's r… (`r3-clarity-daemon-5`) | deferred: files held by other tickets during the scan |
| 154 | 15 | low | Code clarity | crates/overlord/src/swarm/fallback.rs:332,368,432,492,595,635,694 (a: &Session); swarm/re… | Cryptic, role-encoding single-letter names for Session parameters; `s… (`r3-clarity-orch-5`) | fixed |
| 155 | 15 | low | Code clarity | crates/overlord-core/src/guard/rules/context.rs:215 (Ctx::seen), 244-266 (struct Seen, fr… | Inconsistent terminology: `Trace` and `Seen` for the same run record,… (`r3-clarity-rustlib-5`) | deferred: guard-secret-scan-base |
| 156 | 15 | low | Appropriate complexity | crates/overlord/src/daemon/compose.rs parts (235-400) | Long mechanical wiring function (`r3-complex-daemon-11`) | fixed |
| 157 | 15 | low | Appropriate complexity | web/src/features/table/useDataTable.tsx:151-283 useDataTable; :283-404 useTableModel | Long data-table hooks (`r3-complex-web-7`) | declined: useDataTable/useTableModel share ~10 derived values (model, selection, grouping… |
| 158 | 15 | low | Appropriate complexity | web/src/components/ui/sidebar.tsx:321-434 SidebarRail (file 859 lines) | Long UI primitive with many branches (`r3-complex-web-9`) | fixed |
| 159 | 15 | low | Dead code and unused artifacts | crates/overlord/src/pins.rs:1486-1497 end_due (and doc links at pins.rs:8, 376, 751, 1532… | Production function used only by tests (`r3-dead-daemon-2`) | deferred: github-app-overlordd |
| 160 | 15 | low | Design principle adherence | crates/overlord/src/processes/host.rs:33-40 kill_group; crates/overlord/src/processes/run… | Duplicated logic (DRY) with drift: u32-pid-to-process-group SIGKILL w… (`r3-design-daemon-2`) | fixed (pid helper only, per the checker: the kill_group guards differ on purpose) |
| 161 | 15 | low | State management | crates/overlord/src/session_host.rs: RpcHost.opened (l.229), open_home (l.264-277), start… | Hidden per-process state changes a method's behaviour; in-memory map … (`r3-state-api-4`) | declined: no behaviour-preserving fix (see verification) |
| 162 | 12 | low | Code clarity | crates/overlord/src/config/stored.rs:94-381 | Inconsistent naming scheme for setting-key and default constants (`r3-clarity-daemon-4`) | deferred: files held by other tickets during the scan |
| 163 | 12 | low | Appropriate complexity | crates/overlord/src/cli/lavish.rs: parse (l.51-100); cli/doctor.rs: run (l.21-96); cli/re… | Branchy parser/command (`r3-complex-api-11`) | fixed (review, doctor); lavish parse declined: checker found it a flat readable table; mc… |
| 164 | 12 | low | Appropriate complexity | web/src/features/auth/LoginPage.tsx:28-96 LoginPage; web/src/features/notify/Centre.tsx:2… | Long component with many conditional flows (`r3-complex-web-10`) | declined: LoginPage (features/auth) is not in my files and the checker found it already s… |
| 165 | 12 | low | Dead code and unused artifacts | crates/overlord-core/src/guard/mod.rs: GitCall (lines 320-325) | Unreferenced exported type (`r3-dead-rustlib-1`) | deferred: guard-secret-scan-base |
| 166 | 12 | low | Design principle adherence | crates/overlord-core/src/guard/rules/dispatch.rs::prefixed (l.48-52); crates/overlord-cor… | Duplicated logic (DRY): identical `prefixed` helper in two rule modul… (`r3-design-rustlib-5`) | fixed |
| 167 | 10 | low | Appropriate complexity | crates/overlord/src/cli/tree.rs: baseline (l.149-861) | Giant function holding declarative data (`r3-complex-api-5`) | deferred: sec-node-hardening, touch-id-prompt-text |
| 168 | 10 | low | Appropriate complexity | crates/overlord/src/merge/slots/transitions.rs: attach (305-); crates/overlord/src/merge/… | 8-parameter functions with lint allowed, same id-tuple repeated (`r3-complex-orch-5`) | deferred: github-app-overlordd |
| 169 | 10 | low | Appropriate complexity | crates/overlord/src/merge/slots/notices.rs: tell_orchestrator_on, tell_holder, tell_worke… | Parameter clump (db + notify pair) across notice helpers (`r3-complex-orch-6`) | deferred: github-app-overlordd |
| 170 | 10 | low | Dead code and unused artifacts | crates/overlord-core/src/placement.rs: Target::named (lines 46-55) | Production export reached only from tests (`r3-dead-rustlib-2`) | deferred: sec-node-hardening, touch-id-prompt-text |
| 171 | 8 | low | Design principle adherence | crates/overlord-core/src/guard/mod.rs::record_spent (l.556-558) | Unnecessary indirection (KISS): wrapper function that only forwards (`r3-design-rustlib-7`) | deferred: guard-secret-scan-base |
| 172 | 5 | low | Appropriate complexity | crates/overlord/src/merge/land.rs: land (825-927) | Long function, 13 decision points (`r3-complex-orch-7`) | deferred: github-app-overlordd, stale-check-reading |

### One defect, several lenses

- `r3-arch-api-2` (the session-file transcript parser living in the HTTP layer) also reported as `r3-arch-daemon-1`.
- `r3-design-api-1` (the poison-tolerant lock helper bypassed) also reported as `r3-design-daemon-3`.
- `r3-arch-api-1` (api::auth primitives (audit, base64url, live_session) used across the daemon) also reported as `r3-arch-daemon-3`.
- `r3-design-web-1` (the two iframe kits' bridge cores) also reported as `r3-complex-web-8`.
- `r3-state-rustlib-2` (hand-picked sharing of per-line guard state) also reported as `r3-state-rustlib-1`.
- `r3-clarity-orch-3` (merge_event kinds and the merged-in-train detail parsed outside merge/train) also reported as `r3-arch-daemon-2`.

## Findings in detail

### `r3-design-rustlib-1` — Duplicated logic (DRY) with drift: two option_value helpers disagreeing on which occurrence wins (r2-design-rustlib-3, still present; guard/** now free)

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: two option_value helpers disagreeing on which occurrence wins (r2-design-rustlib-3, still present; guard/** now free)
- **Location**: crates/overlord-core/src/guard/argv.rs::option_value (l.80); crates/overlord-core/src/guard/rules/programs.rs::option_value (l.786), callers l.836, 930, 939
- **Evidence**: argv.rs:80 `pub(crate) fn option_value(args, name: &str)` takes the LAST occurrence (its tests at l.193-197 pin last-wins); programs.rs:786 is a private function with the same name taking `names: &[&str]` and returning the FIRST match. The programs.rs copy reads the command text of runuser `-c`/`--command` (l.836), mise/asdf exec `-c` (l.930) and nix-shell `--run`/`--command` (l.939).
- **Verification**: Two same-named option_value helpers exist: guard/argv.rs:80 (pub(crate), single name, last occurrence via rposition) and guard/rules/programs.rs:786 (private, names slice, first match). The programs.rs copy supplies the command text for runuser -c, mise/asdf exec -c and nix-shell --run/--command at programs.rs:836, 930 and 939, so a repeated option is read differently from how the program runs it. This is a real divergence (BUG-class), not only duplication. The file is in guard/rules, which is free. Raised to high by the integrator, who traced the bypass: util-linux su-common.c:1100 (`case 'c': command = optarg`) and nix nix-build.cc:244 (`envCommand = getArg(...)`) take the last occurrence, so `nix-shell --run true --run 'gh pr merge 1'` and `runuser bob -c true -c 'gh pr merge 1'` pass the guard on `true` and run the merge.
- **Impact**: Two same-named helpers in one module tree give different answers for a repeated option; for a guard, reading the first `--run` while the program runs the last means checking text other than what executes. Any fix to option parsing must be made twice.
- **Refactor direction**: Keep one option_value in guard/argv.rs taking several spellings plus an explicit Occurrence::{First, Last}; delete the programs.rs copy and have each caller name the occurrence it relies on today (First for the three programs.rs sites, Last for rules/overlord.rs) so behaviour is preserved.
- **Severity & priority**: High · priority 90 · confidence 0.9
- **Status**: ticket: guard-alias-records-push (guard bypass: the guard reads the first -c/--run, runuser and nix-shell run the last)

### `r3-state-rustlib-1` — Hidden side effect through shared Rc state: git alias definition evaluated in a scratch context that still shares the line's protected-push queue (spends a push yes for a push that never runs)

- **Category**: State management
- **Pattern**: Hidden side effect through shared Rc state: git alias definition evaluated in a scratch context that still shares the line's protected-push queue (spends a push yes for a push that never runs)
- **Location**: crates/overlord-core/src/guard/rules/git.rs define_alias (l.590-617, scratch at l.608-611); crates/overlord-core/src/guard/rules/context.rs isolated (l.335-348); contrast crates/overlord-core/src/guard/rules/gh.rs define_alias (l.141-147)
- **Evidence**: gh.rs define_alias builds its scratch as `Ctx { seen: None, protected_pushes: Rc::new(RefCell::new(Vec::new())), ..isolated(ctx, Some(None)) }` with the comment 'A definition runs nothing: its scratch context owns a push queue nobody reads, so evaluating an alias that would push records no push and spends no yes'. git.rs define_alias builds `Ctx { seen: None, ..isolated(ctx, Some(None)) }` without the fresh queue, and isolated() (context.rs:340-347) replaces only branches, aliases_written, defs, depth and positional, so `..ctx.clone()` shares the line's protected_pushes Rc. Path: `git config alias.p 'push origin main'` with a ladder allowing o/r@main (tests' pusher() world) -> git() builds c = ..ctx.clone() (git.rs:392) -> subcommand 'config' -> define_alias(rest, c) (git.rs:469) -> expand_alias -> git push on scratch -> settle_push pushes (o/r, main) into ctx.protected_pushes (git.rs:1223-1226) -> verdict None -> bash_verdict calls record_spent -> record_protected_pushes -> probe.record_protected_push('o/r','main') (guard/mod.rs:514-518, 557-572). The test at tests/guard_rules.rs:767 covers only the refused case, not the recorded queue.
- **Verification**: BUG: git.rs:608-611 builds the define_alias scratch as `Ctx { seen: None, ..isolated(ctx, Some(None)) }`. isolated() (context.rs:335-348) clones the Ctx, so the scratch shares the line's protected_pushes Rc. gh.rs:143-147 replaces that queue, and its comment says why. Path: expand_alias → git push → settle_push queues (repo, main) (git.rs:1223-1226) → the line passes → record_spent/record_protected_pushes (guard/mod.rs:557-572) records a push that never ran. Impact is a wrongly spent yes, failing closed, not a breach, so medium. The one-line fix (a fresh queue, as in gh.rs) is outside the off-limits guard/mod.rs.
- **Impact**: A line that only defines a git alias records a protected push that never ran, spending an ask-every-time push yes (the exact behaviour gh.rs's comment says definitions must not have); the real push later finds no yes. Root cause is that which per-line state a derived context shares is decided by hand at each construction site.
- **Refactor direction**: Give git.rs define_alias the same fresh `protected_pushes` queue gh.rs uses, or better add a `scratch(ctx)` constructor in context.rs (isolated + seen: None + fresh protected_pushes) and use it from both define_alias functions and the other scratch sites; add a test asserting `pusher().pushed` stays empty after `git config alias.p 'push origin main'`.
- **Severity & priority**: Medium · priority 85 · confidence 0.9
- **Status**: ticket: guard-alias-records-push

### `r3-design-api-2` — Duplicated logic (DRY): settled-child precondition copied between fresh_session and move_session (and ready)

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): settled-child precondition copied between fresh_session and move_session (and ready)
- **Location**: crates/overlord/src/rpc/supervisor/mod.rs:1597-1627 Supervisor::fresh_session; 1657-1684 Supervisor::move_session; 1514-1521 Supervisor::ready
- **Evidence**: Both methods open with the same ~25 lines: `self.awake(..)`, lock, `.entries.get(session).filter(|e| e.ready && e.child.is_some()).ok_or_else(|| Error::refused(format!("rpc {session} is not running")))`, the identical 'it holds a form, so its turn is not over' refusal, then a `get_state` request and the identical `isSettled != Some(true)` -> 'mid-turn' refusal. The ready+child filter and its message are a third time in `ready()` (1514-1521). move_session even builds a `get_state` closure that fresh_session spells out twice inline.
- **Verification**: rpc/supervisor/mod.rs:1598-1623 (fresh_session) and 1662-1686 (move_session) open with the same block: awake, the ready and child-present filter with the 'is not running' refusal, the 'holds a form' refusal, then get_state and the 'mid-turn' refusal on isSettled. The ready and child filter appears a third time in ready() at 1514-1521. A shared helper returning (id, session file) keeps every message and the request order unchanged; only the awake() 'what' label differs per caller and can be passed in.
- **Impact**: The 'settled child' rule (ready, no open form, isSettled) lives in two places; a new condition (e.g. a queued steer) or a refusal wording change must be made twice and can drift, and a third in-place op would copy it again.
- **Refactor direction**: Extract `async fn settled(&self, session, what) -> Result<(u64, Option<String>), Error>` that does awake, the ready/forms check (reusing `ready`'s filter) and the get_state isSettled check, returning the entry id and its session file; call it from both methods.
- **Severity & priority**: Medium · priority 60 · confidence 0.95
- **Status**: fixed

### `r3-arch-daemon-2` — Leaky abstraction / shotgun surgery: watcher re-reads the subjects (tickets) table and merge tables by raw SQL

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction / shotgun surgery: watcher re-reads the subjects (tickets) table and merge tables by raw SQL
- **Location**: crates/overlord/src/watcher/store.rs:101,178,188,197,217,298,546,576 (subjects), :437-456 finalize (merge_event); crates/overlord/src/watcher/progress.rs:64-100 stage; crates/overlord/src/watcher/calibration.rs:126-140 tickets, :204
- **Evidence**: Round 2 r2-arch-daemon-2 (subjects read by raw SQL outside store/) is marked 'fixed (non-held callers)', but watcher/ (free) still has 8 production queries on `subjects` in store.rs (all above its #[cfg(test)] at l.632), 2 in calibration.rs (above l.94 test mod... l.132, l.204) and 1 in progress.rs, repeating the open-ticket predicate (`closed_ts IS NULL`/`IS NOT NULL`) and column names. progress.rs::stage composes subjects, task_links, merge_slot, merge_event and merge_reviews in one hand-written CASE (5 tables, 3 owners). watcher/store.rs::finalize reads merge_event.detail for kind MERGED_IN_TRAIN and parses its text format (`split_whitespace().next()` then `rsplit_once('#')`) to recover the train number, a format written by merge/train.
- **Verification**: watcher/store.rs:97-106 ON_SQL rewrites store/tickets.rs:35-50 held_open_ticket_sql!/head_ticket_sql! inline, and :178-298 repeats `closed_ts IS NULL` where store::tickets::OPEN_TICKET_SQL (l.32) already exists. store.rs:441-453 parses the merged-in-train detail written at merge/train/carried.rs:419 (`{train_name} {sha}`) with split_whitespace/rsplit_once; merge/train/rows.rs:262-270 parses the same detail a second time. The progress.rs:63-100 claim is overstated because it already composes merge::slots SQL macros. Using the shared fragments and a train-owned detail parser keeps the SQL semantics, and merge/train, store/tickets and watcher are not held.
- **Impact**: A change to the subjects schema, to what 'open/closed ticket' means, or to the merged-in-train event's detail text must be found by hand in watcher; nothing fails to compile, and finalize silently drops the train number (falls back to a plain 'merged' note) if merge/train changes its detail wording.
- **Refactor direction**: Add the needed read helpers to store::tickets (closed tickets with created/started/closed ts; open-ticket existence) and a typed `merge::slots::train_of_merged_slot(db,key,slot_no) -> Option<u64>` (or store the train number in its own column/detail parser next to the writer); have watcher call them with the SQL text unchanged. Joins of the watchers table on subjects can stay but use a shared OPEN_TICKET_SQL fragment from store::tickets.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: partly fixed: watcher/calibration.rs is not in this package (its two `subjects` reads stay); progress.rs::stage already composes merge::slots macros (checker: overstated), left as is; merge/train/rows.rs's own sha read of the same detail (last token) stays its own

### `r3-clarity-daemon-3` — Magic strings: on/off switch readers restate the choice list and default the StoredSpec already declares

- **Category**: Code clarity
- **Pattern**: Magic strings: on/off switch readers restate the choice list and default the StoredSpec already declares
- **Location**: crates/overlord/src/watcher/store.rs:124; titles.rs:86; plugins/shown.rs:17; memory/embed.rs:272; memory/index.rs:149; config/panel.rs:47 (vs config/stored.rs:819-1352 choice("on"|"off", ON_OFF), stored_value 1666)
- **Evidence**: Each reader calls stored_choice(db, key, ID, &["on","off"], "on"|"off")? == "on", repeating the literal list and default that STORED declares (e.g. WATCHERS_ENABLED 858 choice("on", ON_OFF), MEMORY_SESSIONS 942 choice("off", ON_OFF)). orchestrator/keep.rs:44 and sweeper/pass.rs:107 instead use stored_value(db,key,SWEEPER_ENABLED)? == "on", which takes the default from the spec: two conventions for one read.
- **Verification**: Six readers repeat the list and default that STORED declares: watcher/store.rs:124, titles.rs:86, plugins/shown.rs:17, memory/embed.rs:272, memory/index.rs:149 and config/panel.rs:47. keep.rs:44 and sweeper/pass.rs:107 instead use stored_value (stored.rs:1666), which takes the default from the spec, so the same read follows two conventions and the defaults can drift. Every repeated default matches the spec today (stored.rs:858, 891, 942, 991, 1342, 1352), so switching the six readers to stored_value(db, key, ID)? == "on" preserves behaviour and does not touch stored.rs; adding the proposed stored_on helper in stored.rs would have to wait until that file is freed.
- **Impact**: Changing a switch's default in STORED changes what the settings panel shows but not what six readers do; the drift compiles and no test links them.
- **Refactor direction**: Add one `stored_on(db, key, id) -> Result<bool>` in config/stored.rs that reads the spec's Choice fallback (as stored_value does) and compares to "on"; use it at every reader listed, including keep.rs and sweeper/pass.rs.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed (without the stored.rs helper: stored.rs is off-limits)

### `r3-design-orch-2` — Duplicated logic (DRY) with drift: four local `git -C <dir> <args>` runners in swarm/

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: four local `git -C <dir> <args>` runners in swarm/
- **Location**: crates/overlord/src/swarm/worktree.rs fn git (L52-62) + GIT_TIMEOUT (L21); crates/overlord/src/swarm/build_cache.rs fn git (L71-76) + GIT_TIMEOUT (L34); crates/overlord/src/swarm/repo.rs fn git (L13-18); crates/overlord/src/swarm/pr_set.rs worktree_branches closure `git` (L31-35)
- **Evidence**: Each one builds `vec!["git", "-C", dir]`, extends it with the args and calls `exec.run(&Call::new(..))`. The copies have drifted. worktree.rs and build_cache.rs each define their own `const GIT_TIMEOUT: Duration = Duration::from_secs(30)`, while repo.rs and pr_set.rs fall back to Call's default RUN_TIMEOUT. worktree.rs returns a struct with js_trim'd out and err, repo.rs returns js_trim'd `Option<String>` on code 0, build_cache.rs returns untrimmed `Option<String>`, and pr_set.rs returns the raw Output and trims at each use. guard/host.rs:55 is a fifth variant outside this slice.
- **Verification**: There are four `git -C dir` runners. swarm/worktree.rs:52-62 uses a 30 s GIT_TIMEOUT and trims out and err. swarm/build_cache.rs:71-76 uses its own 30 s GIT_TIMEOUT and does not trim. swarm/repo.rs:13-18 uses Call's default timeout and trims. swarm/pr_set.rs:31-35 uses the default timeout and returns raw Output. The drift in timeout and trimming is as described. A shared helper with explicit timeout and trim choices per caller preserves behaviour. Put it in an existing free swarm module such as repo.rs, because swarm/mod.rs is off-limits for adding a new module.
- **Impact**: Each copy decides git's timeout and output trimming differently, so a git call's behaviour depends on which swarm file it sits in. Fixing a timeout or trimming policy means finding all four copies.
- **Refactor direction**: Add one swarm-level (or overlord_core::exec) `git(exec, dir, args) -> GitRun { code, out, err }` that trims and uses one named timeout, plus a convenience `git_ok(..) -> Option<String>`. Point worktree.rs, build_cache.rs, repo.rs and pr_set.rs at it. Keep the per-call timeout explicit where a caller needs a different one, so behaviour is preserved.
- **Severity & priority**: Medium · priority 55 · confidence 0.9
- **Status**: fixed

### `r3-design-rustlib-3` — Duplicated logic (DRY) with drift: shell-assignment predicate still written twice after clean.rs moved to context::assignment

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: shell-assignment predicate still written twice after clean.rs moved to context::assignment
- **Location**: crates/overlord-core/src/processes/load.rs::is_assignment (l.19-29); crates/overlord-core/src/guard/rules/context.rs::assignment (l.379-395)
- **Evidence**: load.rs:19 hand-implements `^[A-Za-z_][A-Za-z0-9_]*=`; context.rs:379 implements `^([A-Za-z_][A-Za-z0-9_]*)\+?=` and accepts `+=`. clean.rs (l.21, 351) now uses context::assignment (fixed by #157), leaving load.rs as the only private copy, though its module doc (l.1-3) calls it 'the one definition both readers of a command line share'. For `A+=1 make`, load.rs's command_words takes `A+=1` as the command while the guard treats it as an assignment.
- **Verification**: processes/load.rs:20-28 is_assignment accepts only ^[A-Za-z_][A-Za-z0-9_]*= while guard/rules/context.rs:380-395 assignment accepts ^name\+?= and treats A+=1 as an assignment. load.rs:1-3 claims to be the one shared definition, yet for A+=1 make, command_words (load.rs:33) returns A+=1 as the command while the guard skips it. This is a real behaviour disagreement (BUG-class: the queue and the guard can name different program words). Both files are free and clean.rs already uses context::assignment.
- **Impact**: The process queue and the guard disagree on which word of a line is the program; a rule change must be found and made in both files.
- **Refactor direction**: Have load.rs call context::assignment(word).is_some(), or, if load.rs must keep rejecting `+=`, give that stricter rule an explicit name next to context::assignment so the one definition lives in one place.
- **Severity & priority**: Medium · priority 55 · confidence 0.9
- **Status**: ticket: quality-r3-minor-bugs (unifying the two parsers changes how load.rs reads `A+=1`)

### `r3-design-web-1` — Duplicated logic (DRY): two iframe bridge kits

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): two iframe bridge kits
- **Location**: web/src/features/artifacts/kit/bridgeCore.ts (install, l.168-306; readParent l.125; setScheme l.98) and web/src/features/plugins/kit/bridgeCore.ts (install, l.164-248; readHost l.39; applyTheme l.108; forwardKeys l.136)
- **Evidence**: Both files export an `install(win, parent = win.parent)` with the same skeleton: read a load token from the URL, post a ready frame to the parent, register a message listener that accepts only `event.source === parent`, set SCHEME_ATTRIBUTE on the root, forward app shortcuts by `isAppShortcut(event)` in a capture-phase keydown listener, and return an AbortController-based uninstall. Each has its own bridge.ts that is the same 3-line `install(window)` entry, its own vite plugin, and its own ~330-line bridgeCore.test.ts. The key-forwarding block (`{altKey, code, ctrlKey, key, metaKey, shiftKey}` posted to the parent) is written twice with only the envelope differing (artifact_load_token/type vs token/kind/v).
- **Verification**: Both kits export install(win, parent = win.parent) (artifacts/kit/bridgeCore.ts:168, plugins/kit/bridgeCore.ts:164). Both check event.source === parent (artifacts:127, plugins:41), set SCHEME_ATTRIBUTE (artifacts:99, plugins:115) and forward the same six key fields after isAppShortcut (artifacts:203-206, plugins:140-143); only the envelope differs. This duplicates the iframe trust boundary, and extracting the source check, key forwarding and scheme setter behind a send callback preserves both wire formats.
- **Impact**: A fix to source checking, shortcut forwarding or scheme handling (the iframe trust boundary) has to be made in two kits and two test files, and the two have already diverged on the message envelope.
- **Refactor direction**: Extract the envelope-independent pieces (parent-source check, keydown forwarding taking a `send(frame)` callback, scheme setter) into one module under packages/core/artifacts/kit (which already holds isAppShortcut and SCHEME_ATTRIBUTE) and have both kits call it, keeping each kit's own message vocabulary.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `r3-state-rustlib-2` — Mixed sharing semantics of per-line state spread across many hand-built Ctx literals; module doc names the wrong shared set

- **Category**: State management
- **Pattern**: Mixed sharing semantics of per-line state spread across many hand-built Ctx literals; module doc names the wrong shared set
- **Location**: crates/overlord-core/src/guard/rules/context.rs Ctx (l.186-223), module doc (l.4-6), deeper (l.316-330), isolated (l.335-348); Ctx literals at dispatch.rs:91, 317, 340, 794, 927, 975, 1072; gh.rs:143; git.rs:392, 439, 608; guard/mod.rs root_ctx 608-625
- **Evidence**: Ctx holds five separate Rc cells of per-command-line state (branches, aliases_written, written, protected_pushes, remotes_written) plus defs/positional. Each derived context decides per field whether to share or copy: isolated() copies branches and aliases_written but shares written, protected_pushes and remotes_written; gh.rs scratch replaces protected_pushes; git.rs scratch does not; context.rs:528-543 resets all of them. The module doc (l.4-5) says the shared ones are `defs`, `branches`, `positional`, `remotes_written`, the trace, omitting written/protected_pushes/aliases_written and wrongly listing branches, which isolated() copies. Round 2's r2-state-rustlib-1 (remotes_written lost across copies) and the git/gh define_alias divergence above both come from this shape.
- **Verification**: The context.rs:4-5 doc lists branches as shared. isolated() (context.rs:340) copies branches, and the doc omits written, protected_pushes and aliases_written. Sharing is chosen per construction site: isolated, the gh scratch (gh.rs:143) and the git scratch (git.rs:608) disagree, which caused finding 1. Fixing the doc and adding a scratch() constructor used by both define_alias functions are safe. The full LineState regrouping would change the root_ctx literal in off-limits guard/mod.rs:608, so that part must wait.
- **Impact**: Adding a per-line fact or a new derived context needs editing about 12 construction sites with no single rule for which state crosses a child-process or scratch boundary; mistakes become guard bypasses or spurious spends.
- **Refactor direction**: Group the line-scoped cells into one `LineState` struct behind a single Rc (written, protected_pushes, remotes_written) and the frame-copied ones into another, and expose named constructors (deeper, isolated, scratch) as the only ways to derive a Ctx; correct the module doc to the actual sets. Behaviour preserved apart from fixing the scratch defect above.
- **Severity & priority**: Medium · priority 55 · confidence 0.8
- **Status**: partly fixed: scratch() belongs to guard-alias-records-push

### `r3-arch-api-2` — Inverted layering: daemon subsystems depend on the HTTP layer for session-transcript parsing and an encoding helper (round-1 arch-daemon-5, still present, api/ now free)

- **Category**: Architecture coherence
- **Pattern**: Inverted layering: daemon subsystems depend on the HTTP layer for session-transcript parsing and an encoding helper (round-1 arch-daemon-5, still present, api/ now free)
- **Location**: crates/overlord/src/api/transcript.rs (Role:60, entries_of:817, blob_dir:545, read_transcript_file:905); crates/overlord/src/api/auth/mod.rs:13-17 (base64url); importers watcher/run.rs:23, watcher/calibration.rs:464, plugins/transcript.rs:11, lavish/capability.rs:13-14, plugins/frame.rs:24
- **Evidence**: api/transcript.rs (1339 LOC) is the parser of the agent's session-file format built on session_files::cursor/entry; the watcher loop and plugins import entries_of/Role/blob_dir from crate::api::transcript. base64url is defined in api/auth/mod.rs and imported by lavish and plugins. api in turn depends on lavish, plugins and watcher-fed state (ApiDeps fields lavish, plugins), so watcher/plugins/lavish <-> api form module cycles. Round 1 deferred this only because api/ was held (sec-api-trust); it is free now.
- **Verification**: watcher/run.rs:23 imports Role, blob_dir and entries_of from crate::api::transcript, and watcher/calibration.rs:464 imports blob_dir. plugins/transcript.rs:11 imports from it too, and lavish/capability.rs:13 and plugins/frame.rs:24 import base64url from api::auth. ApiDeps in turn holds Lavish and Plugins (api/mod.rs), so the module dependency is cyclic. The parser functions (entries_of:817, blob_dir:545, read_transcript_file:905) can move to session_files unchanged. The response types should stay in api, because the generated schema.rs:998 names crate::api::transcript::TranscriptEntry.
- **Impact**: A change to the HTTP response shaping risks the watcher's transcript reading and vice versa; the session-file format has no home under session_files/ where readers look for it.
- **Refactor direction**: Move the format half of api/transcript.rs (entries_of, message_entries, Role, blob_dir, read_transcript_file, cursor helpers) to session_files::transcript and keep only response types and routes in api; move base64url/same_bytes to a small util module (or overlord-core). Update the five importers.
- **Severity & priority**: Medium · priority 50 · confidence 0.85
- **Status**: fixed

### `r3-design-web-2` — Duplicated logic (DRY): two approval cards with the same chrome

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): two approval cards with the same chrome
- **Location**: web/src/features/chat/UserApprovalCard.tsx (UserApprovalCardView l.21-95, BADGE l.11) and web/src/features/chat/NodeApprovalCard.tsx (NodeApprovalCardView, BADGE l.20); same section class also in chat/AskCard.tsx:37
- **Evidence**: The two files declare the identical `BADGE: Record<…Tone, 'info'|'ok'|'outline'|'warn'>` map (neutral->outline), the same section class `flex min-w-0 max-w-(--measure) flex-col gap-3 rounded-lg border bg-card px-4 py-3 text-(length:--chat-label)` (a third copy at AskCard.tsx:37), the same header (icon, h3 with CHAT_TEXT, status Badge), the same failure paragraph (`flex items-start gap-2 text-destructive` role=alert with CircleAlertIcon), the same `deciding ? <LoaderCircleIcon animate-spin/> : null` Approve button and Deny button, and the same wrapper list component (`flex min-w-0 flex-col gap-3` mapping cards with deciding/failure/onApprove/onDeny props).
- **Verification**: The BADGE tone map is declared identically at UserApprovalCard.tsx:11 and NodeApprovalCard.tsx:20. The section class string appears at UserApprovalCard.tsx:38, NodeApprovalCard.tsx:73 and AskCard.tsx:37. The failure paragraph (UserApprovalCard.tsx:75, NodeApprovalCard.tsx:128) and the spinner-in-Approve pattern (:85, :138) are also copied. A shared shell with body children keeps the rendered DOM identical.
- **Impact**: Visual or accessibility changes to approval cards (tone mapping, failure text, button states) must be made twice, and the third card family (ask) already drifts in the class string.
- **Refactor direction**: Extract an ApprovalShell (section + header + failure + action row, taking title, tone, body children, labels) and a shared tone-to-badge map in chat/; the two card views supply only their body.
- **Severity & priority**: Medium · priority 50 · confidence 0.9
- **Status**: fixed

### `r3-arch-api-1` — Inverted layering / misplaced ownership: the overlord-wide action audit trail lives in the HTTP auth layer

- **Category**: Architecture coherence
- **Pattern**: Inverted layering / misplaced ownership: the overlord-wide action audit trail lives in the HTTP auth layer
- **Location**: crates/overlord/src/api/auth/audit.rs (AuditEntry, audit, prune, AUDIT_DAYS); importers cli/config.rs:11,169-180; cli/vigie.rs:14,132-145; terminal/mod.rs:28,479-487; retention.rs:21; cli/credential.rs:25; cli/node.rs:25
- **Evidence**: audit.rs's doc says 'Every web action' and writes table web_audit, but 6 modules outside api/ write to it for non-web actions: cli/config.rs (config verbs, ip: None), cli/vigie.rs ('todo.state' from a CLI verb), terminal/mod.rs ('terminal.close' with subject 'overlord'), retention.rs (prune). So CLI and daemon subsystems depend on crate::api::auth for a store function. AuditEntry.outcome is a stringly &'static str ('ok'|'refused'|'error' only in a comment).
- **Verification**: api/auth/audit.rs:1-57 holds the web_audit store; its doc says 'Every web action'. Outside api it is imported by cli/config.rs:11, cli/vigie.rs:14, terminal/mod.rs:28, retention.rs:21, cli/credential.rs:25 and cli/node.rs:25, and AuditEntry.outcome is a &'static str whose allowed values are given only in a comment (audit.rs:20). Moving it to crate::audit is behaviour-preserving if the INSERT and warn text stay the same; api/auth can keep a re-export so the off-limits importers (cli/credential.rs, cli/node.rs, api/routes/vault.rs) need no change for now.
- **Impact**: Any non-HTTP subsystem that must record an action has to reach into the HTTP auth module; the 'web' naming misleads readers about who writes the trail, and moving or changing the API layer drags the CLI, terminal and retention code along.
- **Refactor direction**: Move audit.rs to a top-level crate::audit (or overlord-db) module owning the web_audit table, make outcome an enum serialised to the same strings, and update the importers; api/auth keeps only passkey/session concerns. cli/credential.rs and cli/node.rs importers are off-limits, so their import line changes after sec-node-hardening lands.
- **Severity & priority**: Medium · priority 45 · confidence 0.9
- **Status**: fixed

### `r3-arch-rustlib-1` — Leaky abstraction (partly fixed r2-arch-rustlib-1): a checker documented as pure still writes through its Probe by default

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction (partly fixed r2-arch-rustlib-1): a checker documented as pure still writes through its Probe by default
- **Location**: crates/overlord-core/src/guard/mod.rs: module doc l.1-5, Probe::record_protected_push l.261-266, check_bash l.452-461, classify_bash l.465-474, Spend l.477-481, check_code l.527-550, record_spent/record_protected_pushes l.556-573
- **Evidence**: Module doc still says 'Pure: every fact about the host … comes through Probe' and Probe is documented 'Every fact about the host the checker reads', yet Probe carries a write (record_protected_push, 'spends an ask-every-time yes'). The #156 fix added a Spend::Record/Classify flag: the pub entry point check_bash defaults to Spend::Record, only the pub(crate) classify_bash (one caller, builds.rs:162) opts out, and check_code has no classify mode at all (always calls record_spent on a pass). Callers: overlord/src/guard/session.rs:219,226 and node_exec.rs:58.
- **Verification**: guard/mod.rs:1-5 calls the checker 'Pure' and says every host fact comes through Probe, yet Probe::record_protected_push (l.264) is a write. check_bash (l.452-460) passes Spend::Record by default, and check_code records on every pass (l.543 -> record_spent l.556 -> record_protected_pushes l.561-568). The construct is real and a future read-only caller would silently spend a push authorisation. The file is off-limits (guard-secret-scan-base #161), so it is deferred to that ticket and not fixable here.
- **Impact**: Any new read-only use of the pub check_bash/check_code (dry run, diagnostics, a second classifier in the daemon) silently spends a push authorisation and writes ticket history; nothing in the signature shows the side effect, which is exactly the class of bug #156 fixed for one caller only.
- **Refactor direction**: Make the checker return what it let through (e.g. a Passed { protected_pushes: Vec<(repo, branch)> } next to the verdict), remove record_protected_push from Probe and the Spend flag, and have only guard/session.rs and node_exec.rs record the returned pushes through the host. Behaviour unchanged for today's callers.
- **Severity & priority**: Medium · priority 45 · confidence 0.9
- **Status**: deferred: guard-secret-scan-base

### `r3-clarity-orch-1` — Magic strings: asks.state and asks.kind literals inlined in SQL beside AskState/AskKind enums

- **Category**: Code clarity
- **Pattern**: Magic strings: asks.state and asks.kind literals inlined in SQL beside AskState/AskKind enums
- **Location**: crates/overlord/src/store/asks.rs: AskState 40-69, AskKind 74-77, row_of 132-140, AskRecord::from 277-282, SQL at 216, 252, 361, 397, 407, 411, 423-424, 462, 477, 488, 492, 502
- **Evidence**: AskState::as_str/parse exist, and settle_ask binds state.as_str() at 361. The other queries in the same file spell the states as literals 14 times ('pending' x9, 'gone' x3, 'superseded' x2, 'cancelled' x1). AskKind has no as_str, so 'tool'/'form' appear as SQL literals at 397, 407, 411, 423, 488, 492 and 502, as Rust strings at 135 (`kind == "tool"`, where any other word silently reads as Form) and in a separate match at 280-281. AskRecord.state (264) carries AskRow::outcome()'s vocabulary ('open', 'dismissed', 'withdrawn'), not AskState's ('pending', 'cancelled'), so `state` names two different word sets for one row.
- **Verification**: AskState::as_str/parse exist (store/asks.rs:40-69) but the SQL repeats 'pending', 'gone', 'superseded', 'cancelled' as literals (lines 216, 252, 361, 407, 423-424, 462, 477, 488, 492, 502). AskKind has no as_str; row_of compares kind == "tool" at line 135, and AskRecord::from matches kind separately at 280-281. AskRecord.state is set from AskRow::outcome() (line 277), which uses the 'open'/'dismissed'/'withdrawn' vocabulary, not AskState's words. asks.rs is not on held3.tsv, so the fix is in scope.
- **Impact**: The ask lifecycle is spelled three ways: AskState, about 20 SQL literals, and the outcome words stored in a field named `state`. Renaming or adding a state compiles with missed sites, and a reader of AskRecord.state cannot tell it is not the stored column.
- **Refactor direction**: Give AskKind as_str/parse and use it in row_of and AskRecord. Bind AskState::X.as_str() / AskKind::X.as_str() as parameters in the queries, or add a PENDING_SQL-style const like SlotState::LIVE_SQL. Rename AskRecord.state to `outcome` only if its serialized key keeps the name `state` (serde rename), so the output stays the same.
- **Severity & priority**: Medium · priority 45 · confidence 0.9
- **Status**: fixed

### `r3-complex-api-1` — Long function, high cyclomatic complexity, deep nesting

- **Category**: Appropriate complexity
- **Pattern**: Long function, high cyclomatic complexity, deep nesting
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: launch (l.174-406)
- **Evidence**: 233 lines, ~44 decision points, nesting 4 deep; one body takes the state lock, reconciles a start's spec, refuses a running child, resolves home/omp, spawns, registers the entry, resets watchers, persists, drops the lock and wires tasks (comments narrate each stage).
- **Verification**: launch at crates/overlord/src/rpc/supervisor/child.rs:174-406 really is ~233 lines run under one state lock (lock taken at :181), with stages for closing, spec adoption, refusal, the access overlay, resume, cwd fallback, omp, spawn and register. No crash, race or data-loss path is traced: the single lock is deliberate (doc comment :172) and keeps the function consistent, so high is overstated and this is medium (CC well over 15). Splitting it into sync helpers that take &mut State/&mut Entry keeps the lock scope and the outputs unchanged.
- **Impact**: Lock-held phases and spawn failure paths are hard to reason about or test separately; any change to restart/budget rules touches one 233-line body.
- **Refactor direction**: Extract stages as named methods (adopt_spec, refuse_if_running, spawn_child, register_entry) keeping the lock scope explicit; pass a struct between stages.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed

### `r3-complex-rustlib-1` — High cyclomatic complexity + long function mixing 3 concerns (Parser::compound)

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity + long function mixing 3 concerns (Parser::compound)
- **Location**: crates/overlord-core/src/guard/shell.rs: Parser::compound (lines 833-945)
- **Evidence**: ~113 lines, ~35 decision points, indentation depth 7. One match over 11 CompoundCommand variants; the ForClause arm alone is ~25 lines (builds the `for` words, expands the literal value list, unrolls the body once per plain word) and the tail handles redirects, while/until head-read merging via a `head` variable set in one arm and consumed after the match.
- **Verification**: Parser::compound spans crates/overlord-core/src/guard/shell.rs:834-945 (about 112 lines). It holds an 11-variant match; the ForClause arm (843-867) unrolls the loop body over the plain words. The `head` local is set only in the While/Until arm (898-903) and is read by the redirect tail (925-931), which is the out-of-band coupling the finding describes. Extracting per-variant methods that return the optional head, plus a redirect-tail helper, is a pure refactor that keeps emit order.
- **Impact**: The security-critical shell parser's loop-unrolling and redirect-merging logic is only reachable through a 113-line function; each new compound form grows it further and the `head` out-of-band state couples the WhileClause arm to the trailing redirect code.
- **Refactor direction**: Extract per-variant methods (for_clause, case_clause, if_clause, ...) returning the optional loop head, and a `compound_redirects(head, redirects)` tail; compound() becomes a thin dispatch.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed

### `r3-complex-rustlib-4` — Long flag-parsing if-else chain with index mutation

- **Category**: Appropriate complexity
- **Pattern**: Long flag-parsing if-else chain with index mutation
- **Location**: crates/overlord-core/src/guard/rules/git.rs: parse_push_args (837-909); orchestrator_push (1057-1134)
- **Evidence**: parse_push_args: 73 lines, cc≈29, a 12-branch else-if chain mutating `i` in four different branches (`i += 1`, `i = repo_option.end`) plus 8 mutable locals mirrored into PushArgs. orchestrator_push: 78 lines, cc≈25, ~12 `return refused()` exits, destructures PushArgs while re-scanning raw `args` for force flags (duplicating the `SHORT_FLAGS`/'o'-cluster logic already in parse_push_args lines 880-889), 4 parameters.
- **Verification**: parse_push_args (crates/overlord-core/src/guard/rules/git.rs:837-909) sets `force` for --force, --force-if-includes, --prune, --force-with-lease and -f clusters. orchestrator_push (1057-1134) ignores that field: it destructures with `..` and re-scans the raw `args` (1079-1088), repeating the SHORT_FLAGS/'o'-cluster logic from 880-886. The re-scan does not skip `--`, option values or the word after `-o`, so the two parsers already disagree on edge cases. Today that disagreement only over-refuses, which is not a security hole. A plain_force field computed in parse_push_args is behaviour-preserving only if it reproduces the raw-scan semantics exactly; otherwise those edge cases change from refuse to allow.
- **Impact**: The `-o` cluster/force-flag rule exists twice with different outputs (`force` field is ignored by orchestrator_push, which recomputes `plain_force` from args, excluding --force-with-lease and --force-if-includes); the two can drift.
- **Refactor direction**: Have parse_push_args record `plain_force` (vs lease force) in PushArgs and drop the args re-scan; move the sequential refusal checks of orchestrator_push into small predicates (pushes_everything, follows_tags, mirrors, unreadable_specs).
- **Severity & priority**: Medium · priority 45 · confidence 0.8
- **Status**: declined: a parsed `plain_force` field could turn edge-case refusals into passes; the guard keeps its raw scan

### `r3-complex-rustlib-6` — Long function mixing 4 rule families (tool call rules)

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing 4 rule families (tool call rules)
- **Location**: crates/overlord-core/src/guard/rules/tools.rs: tool_verdict (145-226)
- **Evidence**: 83 lines, cc≈22, 5 parameters, depth 5; four unrelated rules in sequence (MCP action, git-control write paths from `write/edit/ast_edit`, github pr_push/pr_create to protected branch, host-file path reach). The github block derives `branch`, `protected_branch` via nested match, then checks `op == Some("pr_push")` with `protected_branch && let Some(branch) = branch` — pr_create computes the protected set (a probe config + protected_set call) and then discards the result.
- **Verification**: tool_verdict (crates/overlord-core/src/guard/rules/tools.rs:145-226) chains four independent rules. For op pr_create, the github block (182-204) still calls probe.branch, probe.config(remote.origin.url) and protected_set, then returns Ok(None); only pr_push uses the result. That is wasted probe I/O, and a probe error on pr_create still propagates. Splitting the rules into per-rule functions is behaviour-preserving. The early-return for pr_create would stop propagating those probe errors, so that part changes error behaviour.
- **Impact**: pr_create does probe I/O whose result is never used; four rules cannot be tested or reordered independently.
- **Refactor direction**: One function per rule (mcp_rule, git_control_write, protected_pr_push, host_path_reach); in the github rule return early for op != pr_push before computing protected_set.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed

### `r3-arch-api-5` — God module: one route file spans six domains plus terminal text layout and a process-queue cache

- **Category**: Architecture coherence
- **Pattern**: God module: one route file spans six domains plus terminal text layout and a process-queue cache
- **Location**: crates/overlord/src/api/routes/panel.rs (1688 LOC): char_cells/string_width/fit_cells l.74-160; ProcessesState/Processes l.239-370; ticket_* l.463-566; todo_* l.567-1148; followup_* l.1149-1408; pin_* l.1409-1459; alert_dismiss l.1460; process_* l.1493-1669
- **Evidence**: The module doc lists 'the sessions list, a ticket's lifecycle, a todo's triage actions, an alert's dismissal, the processing queue'; the file holds ~45 handlers over tickets, todos (incl. bulk hand-off with its own audit, l.672-935), followups, pins, alerts and processes, plus East-Asian-width cell counting for status text and a OnceLock-cached ProcessesState. PanelSeams.footprint_running (l.56-62) is also the type the daemon imports (daemon/mod.rs:297, daemon/compose.rs:95).
- **Verification**: api/routes/panel.rs mixes cell-width helpers (char_cells:78, string_width:144, fit_cells:149), ProcessesState (239) and handlers for tickets (463+), todos including the bulk hand-off and its audit (567-1068+), followups, pins, alerts and processes. Its module doc (lines 1-5) lists these domains. daemon/compose.rs:95 and daemon/mod.rs:297 import routes::panel::FootprintRunning. Splitting it into a panel/ directory whose mod.rs keeps the router and FootprintRunning at the same paths needs no change to the off-limits routes/mod.rs, api/mod.rs or daemon/mod.rs.
- **Impact**: Any change to one panel domain reopens a 1.7k-line file shared with five others; the daemon depending on a route module's type couples daemon wiring to this file.
- **Refactor direction**: Split into routes/panel/{tickets,todos,followups,pins,alerts,processes}.rs with a mod.rs router merging them; move the cell-width helpers to a text util; define FootprintRunning beside the footprint runner and have PanelSeams reference it.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: fixed

### `r3-arch-daemon-1` — Inverted layering: background subsystems depend on the HTTP layer's transcript parser

- **Category**: Architecture coherence
- **Pattern**: Inverted layering: background subsystems depend on the HTTP layer's transcript parser
- **Location**: crates/overlord/src/watcher/run.rs:23 (use crate::api::transcript::{Role, blob_dir, entries_of}), :273, :375-380; crates/overlord/src/watcher/calibration.rs:464-469; crates/overlord/src/plugins/transcript.rs:11; provider crates/overlord/src/api/transcript.rs (1339 LOC: blob_dir l.545, entries_of l.817, Role l.60)
- **Evidence**: api/transcript.rs is the session-file -> transcript-entry parser (it imports only session_files, date_parse and api::session_tree, no HTTP types beyond utoipa derives). The watcher (a daemon pass, no HTTP) imports Role, blob_dir and entries_of from it in run.rs and calibration.rs, and plugins/transcript.rs maps api::transcript::Role 1:1 to TranscriptRoleV1. blob_dir (the agent's on-disk blob store layout, `blobs/` three levels above a session file) is session-file knowledge defined in the api layer. So watcher -> api -> session_files, while api itself depends on watcher-free daemon modules: the domain parse sits in the outermost layer.
- **Verification**: watcher/run.rs:23 imports Role, blob_dir and entries_of from api/transcript.rs (blob_dir at l.545, entries_of at l.817), and watcher/calibration.rs:464 imports blob_dir. api/transcript.rs:1-9 calls itself the UI-facing parser, yet it uses only session_files, date_parse and api::session_tree, so a UI change to entries_of silently changes the watcher's model input. plugins/transcript.rs:11 is the contract DTO mapping and is reasonably placed. A move into session_files with the imports repointed preserves behaviour; none of the files are held.
- **Impact**: The watcher's evaluation input is defined by a UI-facing module whose doc calls itself 'the one place a UI-facing path parses the agent's format'; a UI-driven change to entries_of (cuts, which notices show, roles) silently changes what the watcher feeds its model. Watcher/plugins cannot be built or tested without the api module.
- **Refactor direction**: Move the format-level parse (Role, TranscriptEntry, entries_of, blob_dir, read_key/entry_key) into session_files (e.g. session_files::transcript); keep api/transcript.rs as the HTTP-facing cursor/paging layer that re-uses it. Repoint watcher/run.rs, watcher/calibration.rs, plugins/transcript.rs and api/events.rs imports; no behaviour change.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: fixed

### `r3-arch-web-1` — Circular dependencies (feature level): the dock is both the shared context every panel reads and the composition root that imports every panel

- **Category**: Architecture coherence
- **Pattern**: Circular dependencies (feature level): the dock is both the shared context every panel reads and the composition root that imports every panel
- **Location**: web/src/features/dock/Dock.tsx:25-36 (imports brief/Brief, plugins/PluginFrame, prompts/SessionPromptTab, terminal/TerminalView) and BODIES/BodyOf 110-134; web/src/features/dock/tabs/{ArtifactsTab,FilesTab,NotificationsTab}.tsx; web/src/features/dock/DockTabs.tsx (plugins/screenIcons); back-edges: artifacts/ArtifactPanel.tsx:24, artifacts/opener.ts:3, brief/{Brief.tsx:11,Note.tsx:38,Pinned.tsx:15}, files/FilePanel.tsx:7, notify/{Bell.tsx:7,NotifyShell.tsx:7}, plugins/PluginFrame.tsx:40, prompts/SessionPromptTab.tsx:11, terminal/useOpenTerminal.ts:4 -> features/dock/DockProvider.tsx
- **Evidence**: An import graph over web/src/features (tests and stories excluded) gives 10 feature-level cycles; 7 of them go through dock: dock<->artifacts, dock<->brief, dock<->files, dock<->notify, dock<->plugins, dock<->prompts, dock<->terminal. dock has the highest in-degree of any feature (12 importing features) and also imports 7 features. Each cycle has the same shape: Dock.tsx/tabs/* import a feature's panel body, and that panel imports useDock/useDockOrNull/useFocusRequest from dock/DockProvider.tsx.
- **Verification**: Dock.tsx:26-29 imports brief/Brief, plugins/PluginFrame, prompts/SessionPromptTab and terminal/TerminalView. Those panels import useDock or useDockOrNull from dock/DockProvider (e.g. brief/Brief.tsx:11, files/FilePanel.tsx:7, artifacts/ArtifactPanel.tsx:24, notify/Bell.tsx:7). The feature-level cycles are therefore real. The root is Dock.tsx and DockProvider.tsx, which held3.tsv lists as off-limits under server-chrome-live-view, so this is deferred: server-chrome-live-view and cannot be fixed now. Not a behaviour bug.
- **Impact**: dock cannot be read, tested or changed without the 7 panel features, and none of those panels can be loaded without the dock module that imports them back; adding a tab kind touches dock and the panel feature both ways. Module cycles also defeat code splitting for the panels the dock bundles eagerly.
- **Refactor direction**: Split the two roles: keep DockProvider/useDock* (the context and hooks the panels read) in a module with no panel imports (e.g. features/dock/context or components/dock), and move the composition (Dock.tsx BODIES/BodyOf and tabs/*) to the shell, which already composes features. Panels then depend on the context only, and the dock body registry depends on the panels; no cycle remains.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: deferred: server-chrome-live-view

### `r3-clarity-orch-2` — Magic strings: task_links.state is a five-word column typed as String, with a three-variant PrState and bespoke state_word/state_of

- **Category**: Code clarity
- **Pattern**: Magic strings: task_links.state is a five-word column typed as String, with a three-variant PrState and bespoke state_word/state_of
- **Location**: crates/overlord/src/store/task_links.rs: state_word 199-205, state_of 207-215, LinkRow.state 612 and left 619-621, SQL at 230, 348, 359, 375, 402, 537, 576, 631-635, 687, 711
- **Evidence**: The column holds 'pending', 'open', 'merged', 'closed' and 'refused' (LinkRow doc at 608-611). PrState covers three of them, and its words come from a private `state_word`/`state_of` pair instead of the as_str convention used by How (33-42) in the same file. LinkRow.state is a String, and left() compares it to "pending" and "open" by hand. The SQL repeats the words as literals 12 times, and the 'pending' INSERT at 348 and 'open' at 711 also inline How::MergeSlot as 'merge-slot' instead of binding How::MergeSlot.as_str().
- **Verification**: LinkRow.state is a String (store/task_links.rs:612), and left() compares it to "pending" and "open" by hand (lines 619-620). The same definition is repeated in the left_links SQL (line 537). PrState has its own state_word/state_of pair (lines 199-215) and does not cover 'pending' or 'refused'. The 'pending' insert at line 348 and the 'open' insert at line 711 spell How::MergeSlot as the literal 'merge-slot'. task_links.rs is not held, so a LinkState enum plus as_str/parse is a behaviour-preserving change.
- **Impact**: The definition of a link 'still to land' exists twice, in LinkRow::left and in left_links' SQL (537), and the two are kept in sync by hand. A typo in a state literal compiles, and 'pending' and 'refused' have no type at all.
- **Refactor direction**: Introduce a LinkState enum (Pending, Open, Merged, Closed, Refused) with as_str/parse plus is_left(), and type LinkRow.state with it. Map PrState into it, replacing state_word/state_of. Bind LinkState::X.as_str() and How::MergeSlot.as_str() in the SQL, or add a LEFT_SQL const used by both left() and left_links. Stored words stay unchanged.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: fixed

### `r3-clarity-orch-3` — Magic strings: merge_event kind constants exist but the writers in their own module still pass literals; several kinds have no name at all

- **Category**: Code clarity
- **Pattern**: Magic strings: merge_event kind constants exist but the writers in their own module still pass literals; several kinds have no name at all
- **Location**: crates/overlord/src/merge/slots/rows.rs:384-410 (event_kind), 415-427 (merged_kinds_sql!, SETTLED_KINDS_SQL); writers merge/slots/calls.rs:83,85,224 (APPROVED); merge/slots/transitions.rs:108,237,359,415,456,458,478,502,567; merge/train/carried.rs:379,419; merge/train/lifecycle.rs:360
- **Evidence**: event_kind defines CALLED, ORDERED, ATTACHED, CANCELLED and MERGED_IN_TRAIN. Yet record_call writes "called" (calls.rs:83), the order writes "ordered" (transitions.rs:108), attach writes "attached" (359), cancel writes "cancelled" (478), and carried.rs:419 writes "merged-in-train", all as literals. These are the writes whose readers (telemetry/pass.rs:29-36, watcher/calibration.rs:242-248) match through the constants. "approved" lives in a separate const, calls.rs:224 APPROVED, outside event_kind. "called-before-review", "head-moved", "head-completed", "ci-override", "ready", "revoked", "extended", "carried-head" and "train-ended" are unnamed. merged_kinds_sql! and SETTLED_KINDS_SQL re-spell the lists as literals; only a unit test (queries.rs:304-305) ties them to MERGED_KINDS/SETTLED_KINDS. Round 2 marked r2-clarity-orch-1 as partly fixed, and the files above are not held.
- **Verification**: event_kind (merge/slots/rows.rs:384-410) defines CALLED, ORDERED, ATTACHED, CANCELLED and MERGED_IN_TRAIN, but the writers in files not on held3.tsv still pass literals: calls.rs:83 'called', calls.rs:85 'called-before-review', transitions.rs:108 'ordered', :359 'attached', :478 'cancelled', :502 'revoked', and train/carried.rs:419 'merged-in-train'. The merged_kinds_sql! and SETTLED_KINDS_SQL lists (rows.rs:415-427) repeat the words. The deferral is overstated: the free writers can adopt the existing constants now. Only the event(kind: &str) signature change, which affects held land.rs, pass.rs and attach.rs, must wait for github-app-overlordd.
- **Impact**: A write and its read can drift: changing event_kind::CALLED would leave calls.rs:83 writing the old word, and calibration would stop finding calls, with no compile error. The kind vocabulary sits in two places (event_kind and calls.rs APPROVED) and partly nowhere.
- **Refactor direction**: In the unheld writers, replace each literal with the matching event_kind constant. Move APPROVED into event_kind, and add constants for the unnamed kinds the module writes. Have `event` take a kind from event_kind (later an enum) once the held merge/ writers can adopt it. Stored words stay unchanged.
- **Severity & priority**: Medium · priority 40 · confidence 0.8
- **Status**: partly fixed: event(kind: &str) stays a &str until github-app-overlordd frees land.rs/pass.rs/attach.rs

### `r3-complex-api-2` — Long function, deep nesting (5), 5 params

- **Category**: Appropriate complexity
- **Pattern**: Long function, deep nesting (5), 5 params
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: on_frame (l.799-918)
- **Evidence**: 119 lines, ~30 decision points, max nesting 5; dispatches on frame type string and updates entry state, watchers and 'due passes' under the lock.
- **Verification**: on_frame at child.rs:799-918 is a 119-line match on the frame-kind string that mutates entry state under the lock and publishes events after the lock is released (:910-916). Moving each arm into its own handler fn is behaviour-preserving if the order of relay, log and publish is kept. Side note, not part of this finding: the early return for untyped frames (~:836-840) skips the publish of a ToolResult already set at :829. This is a minor BUG whose only effect is that the passes run later.
- **Impact**: Frame-kind routing, state mutation and post-lock publication interleave; adding a frame kind means editing a 119-line match.
- **Refactor direction**: One handler fn per frame kind, on_frame as a flat dispatcher returning the due-pass set.
- **Severity & priority**: Medium · priority 40 · confidence 0.8
- **Status**: fixed

### `r3-complex-api-4` — Long function with many parameters and branches

- **Category**: Appropriate complexity
- **Pattern**: Long function with many parameters and branches
- **Location**: crates/overlord/src/cli/mod.rs: prepare (l.706-810), run_leaf (l.640-702)
- **Evidence**: prepare: 105 lines, 7 params, ~23 decision points, nesting 4; run_leaf: 11 parameters, ~12 decisions. Mixes db opening, workspace-key resolution and access-class checks.
- **Verification**: prepare at cli/mod.rs:706-810 does db opening, workspace-key resolution, the access check, the approval gate (:752-787) and a todo id rewrite (:790-795) in one ~105-line function, which mixes concerns. run_leaf at :637-652 has 11 parameters under an allow with the reason "the dispatcher's parts, each used once". prepare could be split into resolve_key, check_access and gate_approval while keeping the order of the errors they return. cli/mod.rs is free for this round.
- **Impact**: Every verb dispatch passes through these; changes to access classes risk db/workspace logic.
- **Refactor direction**: Bundle (path, kind, typed, env, exec, invocation) into a LeafCall struct; split db opening, workspace-key resolution and access check into three functions.
- **Severity & priority**: Medium · priority 40 · confidence 0.75
- **Status**: fixed

### `r3-complex-daemon-3` — Long stagnation pass with deep loop-body logic and 8-parameter helper

- **Category**: Appropriate complexity
- **Pattern**: Long stagnation pass with deep loop-body logic and 8-parameter helper
- **Location**: crates/overlord/src/supervisor/stagnation.rs check (764-883) and notify_main (729-757)
- **Evidence**: check: 120 lines, ~23 branch points, two sequential phases each with `for` + `continue` guards, three separate `lock(deps.db)` scopes inside the second loop body (alert record, open_since, pushed_at x2), a `match (first, again)` to choose due kind, and an `if let ... && notify_main(...).await?` chain. notify_main takes 8 parameters (slug, session, kind, mark, subject, body, line + deps) and carries `#[allow(clippy::too_many_arguments)]` whose reason admits the fields belong together.
- **Verification**: check() (crates/overlord/src/supervisor/stagnation.rs:764-883) is about 120 lines with two phases, three lock(deps.db) scopes in the second loop body (l.810-840) and a match on (first, again). notify_main (l.725-757) takes seven &str and carries an #[allow(clippy::too_many_arguments)] with a stated reason, so that part is intentional. Still, the seven same-typed arguments can be swapped without a compile error, and the loop body cannot be tested on its own. An Episode/Tell struct and an extracted per-ticket function would preserve behaviour.
- **Impact**: Episode identity (slug, session, mark) and the tell (kind, subject, body, line) are loose strings of the same type (&str x7): argument transposition compiles. The loop body is the unit to test but cannot be called on its own.
- **Refactor direction**: Introduce `struct Episode<'a>{slug,session,mark,line}` and `struct Tell<'a>{kind,subject,body}`; extract the loop body into `async fn weigh_one(deps,thresholds,p,run,trees)->Result<Option<String>>` and the alert write into `open_stagnant_alert(db,deps,...)`; remove the allow.
- **Severity & priority**: Medium · priority 40 · confidence 0.75
- **Status**: fixed

### `r3-complex-orch-1` — Long function mixing abstraction levels / high branch count

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing abstraction levels / high branch count
- **Location**: crates/overlord/src/swarm/dispatch.rs: start (lines 513-618)
- **Evidence**: 106 lines, 6 parameters (plus a 7-field destructured Prepared), ~20 decision points (if/match/&&/? arms). One body does five jobs: readiness check + move into worktree with two distinct error-recovery branches (surely_unmoved / go_home / discard), hook context building, record, prompt delivery with a tri-state tried/started/waits outcome, and JSON result assembly. Failure branches repeat `undo(s, exec, to, moved, worktree).await; return Err(e)` twice.
- **Verification**: swarm/dispatch.rs start (513-618) is ~106 lines with ~18-20 decision points (ready_now guard, three-part move condition, surely_unmoved/go_home, body/record Err arms, tried/started/waits matches). The two `undo(...).await; return Err(e)` arms and the move/go_home block are real extractable units; the file is not held. A pure extraction is behaviour-preserving if await order and log/event order are kept.
- **Impact**: The move-recovery matrix and the delivered/may-have-taken/waits matrix are only testable through the whole dispatch; a change to one of them must be read in the context of all the others.
- **Refactor direction**: Extract `move_into_worktree(...) -> Result<Option<&str>, Error>` (the ready/move/go_home block), `deliver_start(...) -> (started, waits)` (the prompt + log + undelivered classification), and `start_result(subject, started, to, todos)`; wrap the two `undo`-on-error arms with one `or_undo` helper.
- **Severity & priority**: Medium · priority 40 · confidence 0.8
- **Status**: fixed

### `r3-complex-rustlib-2` — High cyclomatic complexity: dispatch with ~30 sequential early-return stages (guard dispatch)

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity: dispatch with ~30 sequential early-return stages (guard dispatch)
- **Location**: crates/overlord-core/src/guard/rules/dispatch.rs: dispatch (614-736), run_outer (177-252)
- **Evidence**: dispatch: ~123 lines, cc≈35, ~28 ordered `if let ... return` stages (identity forge, tool commands, builtins, writing_program, env/sudo, HTTP, git config, vault, xargs, kill pattern, host_reach called twice at two positions, shells, interpreters, path heads). run_outer: 76 lines, cc≈22, depth 5 (for > for > if-let > if-let) mixing redirect-write checks, host-file read check, assignment checks and the dispatch hand-off; it recomputes `assignment(w)` take_while twice (leading count and `assigned`).
- **Verification**: dispatch (crates/overlord-core/src/guard/rules/dispatch.rs:614-736) is a long chain of ordered `if ... return` stages, and its verdict order is load-bearing. host_reach appears twice: at 653, inside the HTTP branch, which returns, and at 684 for everything else. That is not a duplicate, but it shows how fragile the ordering is. run_outer (177-252) computes the assignment take_while twice, once at 179 (`leading`) and once at 222-225 (`assigned`/`start`). Splitting the function into ordered phase functions and computing `assigned` once preserves behaviour if the stage order is kept.
- **Impact**: Verdict order is load-bearing (earlier stage shadows later) but expressed only by statement position, so inserting a stage requires reading the whole function; host_reach appears at two places and the duplicate-looking order is easy to break.
- **Refactor direction**: Split dispatch into named phases (pre_resolution, tool_command, wrapper_chain, program_run), each returning Check, and chain them; split run_outer into check_redirect_writes, check_redirect_reads, check_assignments, and compute `assigned` once.
- **Severity & priority**: Medium · priority 40 · confidence 0.8
- **Status**: partly fixed: dispatch's verdict-order chain kept

### `r3-complex-web-1` — Long hook with many refs/effects and wide return surface

- **Category**: Appropriate complexity
- **Pattern**: Long hook with many refs/effects and wide return surface
- **Location**: web/src/features/chat/useChipEditor.ts:142-330 useChipEditor
- **Evidence**: ~190-line hook: 7 use(Reducer|Ref|LayoutEffect|Callback) sites, ~18 decision points, 6 refs (mirror, known, writing, promote, caretAfter, drawnText) mutated across effects and handlers, returns 12 members (dispatch, drawnText, editor, load, mirror, onChange, onCopy, onCut, onScroll, onSelect, replace, write); one effect disables Biome's exhaustive-deps
- **Verification**: useChipEditor spans web/src/features/chat/useChipEditor.ts:142-330 with six refs (mirror, known, writing, promote, caretAfter, drawnText at ~157-170), two layout effects (one biome-ignore on exhaustive deps) and a 12-member return. The ref coupling between handlers and the every-render layout effect is real comprehension cost; pure helpers already sit above (howChanged, withWritten, copyWire), so extracting caret-restore/promotion into small hooks is feasible without behaviour change if effect order is kept.
- **Impact**: Ref-coupled ordering between handlers and layout effects can only be understood by reading the whole hook; hard to test without rendering
- **Refactor direction**: Extract the caret/promotion refs and their effects into small hooks (useCaretRestore, useChipPromotion) and move clipboard handlers (onCopy/onCut) beside the pure reducer helpers
- **Severity & priority**: Medium · priority 40 · confidence 0.8
- **Status**: fixed

### `r3-design-daemon-1` — Duplicated logic (DRY) with drift: six hand-written temp-file-and-rename atomic writes

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: six hand-written temp-file-and-rename atomic writes
- **Location**: crates/overlord/src/omp.rs:318-345 write_if_changed; crates/overlord/src/config/daemon.rs:240-268 write_private; crates/overlord/src/models_file.rs:99-113 commit; crates/overlord/src/processes/files.rs:201-214 write_atomic; crates/overlord/src/ci_main/state.rs:113-116 RunState::save; crates/overlord/src/session_files/session.rs:237-243 rewrite_onto (also swarm/brief.rs:144 write_atomic in the orch slice)
- **Evidence**: Each file names its own temp file, writes it and renames it over the target, and the copies disagree. The temp name is unique per write (pid plus an AtomicU64 counter) in omp.rs, config/daemon.rs and models_file.rs. It is pid only in processes/files.rs, session_files/session.rs and swarm/brief.rs, and fixed (`path.with_extension("json.tmp")`) in ci_main/state.rs, so two concurrent writers in one process would share a temp file. On failure, omp.rs, config/daemon.rs and models_file.rs remove the temp file, while processes/files.rs, ci_main/state.rs, session_files/session.rs and brief.rs leave it behind. Only config/daemon.rs syncs before the rename. Only config/daemon.rs and processes/files.rs create the file 0600. omp.rs, a module about the omp harness, already exports `write_if_changed` and `io_error` as pub(crate), and isolation/session.rs and skill_source_entries.rs import them from there.
- **Verification**: Copies verified: omp.rs:318-336 (pid+counter, remove on error, optional perms), config/daemon.rs:240-268 (create_new 0600, sync_all), models_file.rs:99-113, processes/files.rs:201-214 (pid-only temp, 0600, no cleanup), ci_main/state.rs:113-116 (fixed json.tmp, no cleanup), session_files/session.rs:236-241 (pid-suffixed), swarm/brief.rs:144 (pid-only). The drift is real; some sites carry real differences (omp.rs follows symlinks, skip-if-same; session rewrite). config/daemon.rs is held (sec-node-hardening etc.) so that site cannot be migrated now; the rest can. Unifying changes error mapping per site, so the helper must keep per-site error conversion.
- **Impact**: The durability and privacy rules for writing state are spread over 7 places that have already drifted: a fixed or pid-only temp name lets concurrent writers clobber each other, and a failed write can leave temp files behind. A change to the policy, such as adding fsync, means finding every copy, and new code copies whichever version it sees first.
- **Refactor direction**: Move one `atomic_write(path, bytes, AtomicOpts { mode, sync, skip_if_same })` into a neutral crate module, for example crate::fsutil, next to crate::locks. Give it the strictest current behaviour: a pid-plus-counter temp name, removing the temp file on error, and optional 0600 mode and fsync. Make all seven sites call it, keeping each site's current mode and sync choices. Also move io_error out of omp.rs.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: partly fixed: config/daemon.rs write_private is off-limits (held: sec-node-hardening …), deferred: sec-node-hardening; io_error left in omp.rs (callers in skill_sources*, unrelated to the write)

### `r3-design-web-4` — Duplicated logic (DRY): inline error line repeated ~30 times

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): inline error line repeated ~30 times
- **Location**: web/src/features (role="alert" paragraphs): features/inbox/InboxPage.tsx:305, memory/MemoryPage.tsx:456, shell/RestartDialog.tsx:51, upgrade/UpgradeDialog.tsx:97, usage/Usage.tsx:363 and :524, chat/TreeDialog.tsx:92 and :97, brief/QuestionBand.tsx:95, chat/ModelPicker.tsx:365,370,412, setup/SetupPage.tsx:246, plugins/ConsentDialog.tsx:89, settings/PluginsPane.tsx:504, settings/roles/RoleModel.tsx:119
- **Evidence**: `rg 'role="alert"'` in web/src finds 33 sites. At least a dozen are `<p className="text-sm text-destructive" role="alert">`; others use `text-xs`, `text-pretty`, or `text-muted-foreground text-sm` (ConsentDialog, PluginsPane, RoleModel) for the same job. components/ui/alert.tsx and components/panel/Callout.tsx already exist but these sites do not use them.
- **Verification**: web/src has 27+ role="alert" sites. Several are the exact <p className="text-sm text-destructive" role="alert"> (InboxPage.tsx:305, MemoryPage.tsx:456, TreeDialog.tsx:92/97). Others drift to text-xs (ModelPicker.tsx:365/370/412, QuestionBand.tsx:95) or to muted text (ConsentDialog.tsx:89, PluginsPane.tsx:504, RoleModel.tsx:119). An ErrorLine component that takes the class as a prop (size or tone) preserves each site's current output.
- **Impact**: The error look (size, tone, role) is decided per call site and has drifted (destructive vs muted, xs vs sm); a11y or style change means touching 30 files.
- **Refactor direction**: Add one small `ErrorLine` (role=alert, destructive, size prop) in components/ and use it for the plain-paragraph cases.
- **Severity & priority**: Medium · priority 40 · confidence 0.8
- **Status**: fixed

### `r3-state-api-1` — Mutable globals chained by call order: process-wide OnceLocks whose parameterised initialiser ignores its arguments after the first caller

- **Category**: State management
- **Pattern**: Mutable globals chained by call order: process-wide OnceLocks whose parameterised initialiser ignores its arguments after the first caller
- **Location**: crates/overlord/src/isolation/mod.rs: static DAEMON (l.48), daemon_isolation (l.51-56), daemon_spawner (l.59-62), credential_run_as (l.66-83), hosting_parts (l.87-103); crates/overlord/src/isolation/session.rs: static SPAWNER (l.27), boot (l.40-44), spawner_ready (l.115-121), Isolation::for_daemon (l.186-212)
- **Evidence**: SPAWNER is set as a side effect of boot() when args[0]=="daemon" (session.rs:43) and read by the no-parameter spawner_ready() inside Isolation::for_daemon (session.rs:193). DAEMON is filled by DAEMON.get_or_init(|| Isolation::for_daemon(env, overlord_exe)) (mod.rs:52-55): its doc says it is 'made once, at the daemon's start', but nothing makes it at a fixed point. Whichever of hosting_parts (called from rpc/hosting.rs:96 HostingOptions::for_daemon) or credential_run_as (called from cli/credential.rs:461) runs first builds it, from that caller's env; later callers' env and overlord_exe are silently ignored. daemon_spawner() (no parameters, used by vault/run.rs:195) returns None until one of those two has run. The tests in tests/rpc_hosting.rs:768 and :835 call HostingOptions::for_daemon(&fake.env, ...) and so freeze DAEMON for the whole test binary from the first test's fake env. They then overwrite options.processes but keep the `users` taken from the global.
- **Verification**: DAEMON is filled by get_or_init(|| Isolation::for_daemon(env, overlord_exe)) (isolation/mod.rs:52-55), so the env and exe of later callers are ignored. daemon_spawner() returns None until hosting_parts (rpc/hosting.rs:96) or credential_run_as (cli/credential.rs:461) has run, and vault/run.rs:195 depends on that. In production every caller passes the same process env, so this is hidden coupling and a test-isolation hazard (the OnceLock is shared across tests in tests/rpc_hosting.rs:768,835), not a BUG. The fix described needs call-site changes in cli/credential.rs and vault/run.rs, both off-limits (sec-node-hardening). daemon/mod.rs:528 is very likely inside runtime(), also off-limits, but I did not confirm this.
- **Impact**: Whether sessions run isolated, and whether with_credentials can run as a session user, depends on three globals and the order in which unrelated subsystems first touch them, not on the arguments passed. A test that sets OVERLORD_SESSION_USERS in its Env cannot get isolation if another test in the same binary ran first, and vice versa. A reader of hosting_parts(env, exe) cannot tell from the signature that env is ignored after the first call.
- **Refactor direction**: Build the Isolation once at the composition root (daemon boot, next to start_spawner), passing it the spawner's start result as a value. Hand the Option<Arc<Isolation>> explicitly to HostingOptions::for_daemon and to the credential/vault paths, for example through ApiDeps or the verb context, in place of daemon_isolation, daemon_spawner and the two statics. Tests then construct their own Isolation, or none.
- **Severity & priority**: Medium · priority 40 · confidence 0.85
- **Status**: deferred: sec-node-hardening

### `r3-arch-rustlib-2` — Leaky abstraction / layering: shipped (frozen) migration steps call live library code (re-report of round-1 arch-rustlib-1, no longer off-limits)

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction / layering: shipped (frozen) migration steps call live library code (re-report of round-1 arch-rustlib-1, no longer off-limits)
- **Location**: crates/overlord-db/src/migrations.rs: step 39 cut via overlord_core::call_markup::{cut,MARKERS} l.2668,2680; step 9 backfill_provenance overlord_core::citation::provenance l.3170; prompt-layer steps overlord_core::prompt_layer/prompt_doc l.4247-4550; step 54 crate::history::create_and_backfill l.553 -> crates/overlord-db/src/history.rs l.5-8,83 (overlord_core::ticket_history entry builders)
- **Evidence**: migrations.rs states shipped steps never change, yet 4 shipped steps execute live overlord-core functions/types (call_markup has a live consumer watcher/state.rs; prompt_layer/prompt_doc have 7/12 live consumers; ticket_history 13). history.rs mixes the frozen step-54 DDL (TABLE) and backfill with the live insert() that overlord/src/store/history.rs:23 calls at runtime.
- **Verification**: Shipped steps call live core code: call_markup::cut and MARKERS (migrations.rs:2668,2680), citation::provenance (l.3170), prompt_layer and prompt_doc (l.4247-4342), and history::create_and_backfill (l.553). history.rs:1-33 mixes the frozen step-54 TABLE and backfill with the live insert(). So editing those core modules changes what an unrun step writes, against the append-only rule at migrations.rs:5. The fix means copying sizeable logic into frozen steps and re-pointing their imports, so it touches frozen code.
- **Impact**: An edit to call_markup, prompt_layer, prompt_doc or ticket_history entry builders silently changes what an unrun shipped step writes on an older or fresh db, so two dbs at the same user_version can differ; a type change can break compiling a step that must not change.
- **Refactor direction**: Give each shipped step private frozen copies of what it needs (e.g. a migrations/frozen submodule with cut_call_markup, provenance, the prompt-layer row writer and the step-54 entry builders), and split history.rs into the live insert and the frozen step-54 TABLE/backfill. Data written stays byte-identical.
- **Severity & priority**: Medium · priority 35 · confidence 0.8
- **Status**: deferred: frozen migration code

### `r3-arch-web-2` — Leaky abstraction: workspace identity (project, main session, workspace name) is served through the dock's context, so panels depend on the dock to learn which workspace they are in

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: workspace identity (project, main session, workspace name) is served through the dock's context, so panels depend on the dock to learn which workspace they are in
- **Location**: web/src/features/dock/DockProvider.tsx:50-57 (DockApi.project, .workspace, .main) and 259-270 (DockProvider props); readers: features/brief/Brief.tsx:85, brief/Note.tsx:202, brief/Pinned.tsx:134, prompts/SessionPromptTab.tsx:98, plugins/PluginFrame.tsx:180-183 (dock.project), chat/ChatHead.tsx:94, chat/ComposerMenus.tsx:143, chat/SessionChat.tsx:118 (dock?.main); contrast chat/{Chip.tsx:146,Message.tsx:35,TaskText.tsx:10} (useSearch({ strict: false }).project), notify/NotifyShell.tsx:57 and workspace/Page.tsx (project as a prop)
- **Evidence**: DockApi carries `project`, `workspace` and `main`, which are not dock state: DockProvider only receives them as props and passes them through. 8 consumers read only these fields from useDock()/useDockOrNull() (e.g. SessionPromptTab: `const { project } = useDock()`; Brief: `{ main, project, openFile }`). Other components get the same project from the URL search (3 files) or a prop. There is no single owner of 'the current workspace'.
- **Verification**: DockApi carries project, workspace and main (DockProvider.tsx:53-57), which DockProvider only receives as props and passes through (DockProvider.tsx:261-269). Readers such as chat/ChatHead.tsx:8, chat/SessionChat.tsx:14 and brief/Brief.tsx:11 depend on the dock for workspace identity, while other components get the project from the URL search or a prop. The fix means changing DockProvider.tsx, which is off-limits (deferred: server-chrome-live-view). Not a behaviour bug.
- **Impact**: Panels that need nothing but the project import the dock module, which creates the dock<->brief/prompts/plugins cycles above and makes them throw (useDock) outside the shell; three channels for one value make it unclear which one is authoritative when they diverge (the dock's project prop vs the URL).
- **Refactor direction**: Give workspace identity one owner: a small WorkspaceContext (project, workspace name, main) provided by the _authed layout or the shell, read through one hook by every component; drop project/workspace/main from DockApi (the dock reads the hook itself) and replace the useSearch({ strict: false }).project reads with the same hook.
- **Severity & priority**: Medium · priority 35 · confidence 0.8
- **Status**: deferred: server-chrome-live-view

### `r3-complex-api-8` — Long handler mixing concerns

- **Category**: Appropriate complexity
- **Pattern**: Long handler mixing concerns
- **Location**: crates/overlord/src/api/routes/mcp.rs: answer (l.129-234), call_tool (l.243-325); api/routes/auth.rs: login (l.462-552), register_passkey (l.303-390); api/routes/plugins.rs: plugin_frame (l.324-408)
- **Evidence**: answer 106 lines nesting 4; login 91 lines; register_passkey 88 lines/18 decisions; call_tool 83 lines/14 decisions: HTTP parsing, authorisation, business rules and response shaping in one body.
- **Verification**: The long handlers exist: mcp.rs:129 answer parses the message, resolves the role and dispatches on method in one body, and auth.rs:303 register_passkey chains about 8 early-return gates plus a transaction. The impact is overstated. auth.rs register_passkey and login take (&Call, &[u8]) rather than axum extractors, and plugins.rs:324-408 plugin_frame is a linear guard sequence that is easy to read. Extracting each pure decision (method dispatch in answer, the tx body in register_passkey) is behaviour-preserving if the error text and audit order are kept.
- **Impact**: Handlers can only be exercised via full HTTP requests.
- **Refactor direction**: Extract the pure decision (validate request -> Outcome) from the axum handler so it is unit-testable; map Outcome to a response in the thin handler.
- **Severity & priority**: Medium · priority 35 · confidence 0.7
- **Status**: partly fixed: plugins.rs plugin_frame left as is (checker: a linear guard sequence, easy to read)

### `r3-complex-daemon-1` — God startup function: one async fn sequences ~20 unrelated boot concerns

- **Category**: Appropriate complexity
- **Pattern**: God startup function: one async fn sequences ~20 unrelated boot concerns
- **Location**: crates/overlord/src/daemon/mod.rs serve (lines 503-705)
- **Evidence**: 203 lines, 6 parameters, ~30 branch points, nested async block (`let ran = async {...}.await`) with match-in-match-in-match on lines 655-672 (rt.open_swarm -> retire_legacy_roles -> Ok/Err arms) plus two `if env.get("OVERLORD_UNDER_TEST").is_none()` spawn_blocking blocks, the omp readiness loop, mimic sync, mesh relay, voice carry, build-cache sweep, skill-source migration, marketplace migration, orphan reaping and shutdown ordering all inline in one body.
- **Verification**: serve (crates/overlord/src/daemon/mod.rs:503-705) is about 200 lines that sequence the skill migration, hosting, runtime, cron, mimic sync, mesh relay, voice carry, build-cache sweep, the omp readiness loop, off-pin probes and shutdown inline. The boot order rests on comments such as 'Before the sessions load' (l.518) and 'Before the server stops'. The file is listed in held3.tsv for sec-node-hardening and touch-id-prompt-text, so it cannot be refactored now.
- **Impact**: Boot order is a hidden contract (comments carry 'before X' constraints); any change risks reordering. A single failure path (`?` inside the async block) vs outside is easy to get wrong, and none of the steps is unit-testable without starting the whole daemon.
- **Refactor direction**: Extract named steps: `spawn_boot_side_tasks(&env,&clock,&open_db,&hosting,&rt)` (mimic sync, mesh relay, voice carry, omp readiness loop, off-pin/marketplace probes gated by one `under_test` helper), `retire_legacy_homes(&rt,&hosting)` (flattens the nested match to one `match` with a logged error), and `shutdown(...)`. Keep serve as the ordered list of calls.
- **Severity & priority**: Medium · priority 35 · confidence 0.85
- **Status**: deferred: sec-node-hardening, touch-id-prompt-text

### `r3-design-rustlib-2` — Interface segregation gap: one 24-method Probe trait mixing git facts, shell config, merge-slot ownership, push-ladder authorisation, a write, vault scan and MCP tool lookup

- **Category**: Design principle adherence
- **Pattern**: Interface segregation gap: one 24-method Probe trait mixing git facts, shell config, merge-slot ownership, push-ladder authorisation, a write, vault scan and MCP tool lookup
- **Location**: crates/overlord-core/src/guard/mod.rs::Probe (l.208-295)
- **Evidence**: Probe is documented 'Every fact about the host the checker reads' (l.207) yet holds 24 methods across ~6 concerns, including a write `record_protected_push` (l.264) and 7 defaulted no-op methods (file_kind, program_path, protected_branches, protected_push, record_protected_push, renumber_push, vault_scan, overlord_tool). The production NodeExecProbe (crates/overlord/src/guard/node_exec.rs:123-225) stubs config, config_all, url_rewrites, gh_aliases, shell_defs and env with empty answers (6 of its 18 overridden methods). Because the write sits on the read interface, guard/mod.rs had to add a Spend::{Record,Classify} flag and a parallel classify_bash entry point (l.452-490) so read-only callers do not spend a push yes.
- **Verification**: guard/mod.rs:208-295 holds a 24-method Probe trait including a write (record_protected_push) and seven defaulted no-ops; NodeExecProbe (crates/overlord/src/guard/node_exec.rs:123-225) stubs six facets. The Spend::{Record,Classify} flag and classify_bash at mod.rs:452-473 work around the write on a read interface. The defect is rooted in guard/mod.rs, which held3.tsv lists under guard-secret-scan-base, so it may only be reported as deferred.
- **Impact**: Every Probe implementor (2 production, 5+ test fakes) carries the whole surface; defaulted no-ops hide which facts a host really supplies, and a read-only caller can only avoid the hidden write by knowing to call a different entry point.
- **Refactor direction**: Split Probe into focused traits grouped by consumer (repo/git facts, session/merge-slot facts, push ladder), and move record_protected_push off the trait: have check_bash/check_code return the protected pushes they let through and let the guard's own check path record them, which also removes the Spend flag and classify_bash.
- **Severity & priority**: Medium · priority 35 · confidence 0.85
- **Status**: deferred: guard-secret-scan-base

### `r3-arch-orch-1` — Layer inversion / bidirectional dependency: the store (persistence) layer calls up into the merge and watcher domain modules

- **Category**: Architecture coherence
- **Pattern**: Layer inversion / bidirectional dependency: the store (persistence) layer calls up into the merge and watcher domain modules
- **Location**: crates/overlord/src/store/sessions.rs:22-23,701-731,787 (write_main, rename_session_in); store/workspaces.rs:12-13,161 (init_workspace); store/tickets.rs:664,677,710 (assign, Assigned), 740,768-769,839 (unassign, close, remove); store/task_links.rs:247,404,415,580,634,688
- **Evidence**: store imports domain modules in 4 files: sessions.rs uses merge::slots::Slot and merge::train::Train and calls merge::slots::rename_live_slots_session (l.787) and merge::train::rename_driver_in (l.730); workspaces.rs returns Vec<(Train, Vec<Slot>)> from init_workspace; tickets::assign calls merge::slots::move_live_slots twice inside its transaction (l.677, l.710) and returns merge::slots::MovedSlot; tickets::{unassign,close,...} call watcher::store::{pause,finalize,forget} (l.740, 768-769, 839); task_links.rs splices 5 SQL macros owned by merge::slots (link_settled_by_slot_sql, link_base_of_slot_sql, merged_kinds_sql, link_merged_by_slot_sql x2). The reverse edges also exist: merge/slots/{calls,notices,reviews,rows,settle,transitions,views}.rs import store::{sessions,tickets,task_links,history,stored}, and watcher/store.rs imports store::{stored,workspaces,history}. So store <-> merge::slots, store <-> merge::train and store <-> watcher::store are all two-way.
- **Verification**: The coupling is real. store/tickets.rs:677,710 calls merge::slots::move_live_slots inside the assign transaction, and :740,768-769,839 call watcher::store::{pause,finalize,forget}. store/sessions.rs:730,787 call merge::train and merge::slots. task_links.rs:404-634 splice merge::slots SQL macros. The cascades sit in store on purpose, so that they share the same db.atomically transaction (tickets.rs:668-670 doc). Lifting them out would change the contract of store::tickets::{assign,close,unassign}, which many tests call directly (tests/tickets.rs, watcher/store.rs:827+, node/offline/tests.rs:671 in an off-limits node/**). It also touches off-limits callers such as swarm/reassign.rs. A behaviour-preserving fix is feasible, but it is large and not cleanly in scope.
- **Impact**: store is not a leaf, so its modules cannot be read or changed without the merge state machine and the watcher. A change to a slot SQL fragment or to slot/train move semantics edits store files. The ticket/session cascades (reassign moves slots, a main rename ends trains, a close finalizes the watcher) sit inside the row layer, out of sight of the swarm/merge callers that own those rules.
- **Refactor direction**: Keep store as row access for its own tables. Move the cross-entity cascades up one layer, without changing behaviour: e.g. a swarm-level assign/rename/close that runs store::tickets::assign_row, merge::slots::move_live_slots and watcher::store::pause in one db.atomically. Have init_workspace/write_main return the renamed (from,to) pair and let the caller end the trains. Move the merge_slot SQL fragments that task_links needs into a store-side query module, or have merge expose a view that task_links reads.
- **Severity & priority**: Medium · priority 30 · confidence 0.75
- **Status**: deferred: files held by other tickets during the scan

### `r3-design-orch-3` — Interface segregation gap: 30-method Backend trait carries nine node-placement methods that only the remote backends implement

- **Category**: Design principle adherence
- **Pattern**: Interface segregation gap: 30-method Backend trait carries nine node-placement methods that only the remote backends implement
- **Location**: crates/overlord/src/rpc/backend.rs trait Backend (L27-188): node_of, nodes, links, place, ask_approval, unplace, unlink, parked, choose_offline (default bodies L81-150)
- **Evidence**: Backend declares 30 methods. Only RemoteBackend (rpc/remote.rs:176) and Routed (rpc/remote.rs:554) override the nine node methods. Supervisor (rpc/supervisor/mod.rs:2056), OnRuntime (rpc/on_runtime.rs:46) and FakeHost (rpc/fake.rs:396) inherit defaults that return None, an empty Vec or `Error::refused` (place, ask_approval and choose_offline refuse; unplace and unlink are no-ops). That is 9 of 30 methods (30%) refused or no-op for three of five implementors. Callers of those methods sit in cli/node.rs, node/move.rs, session_host.rs:334-426 and swarm/spawn.rs:104,139.
- **Verification**: Backend (rpc/backend.rs:27-188) gives nine node methods default bodies at L81-148: place, ask_approval and choose_offline refuse; node_of, nodes, links and parked return None or empty; unplace and unlink do nothing. Only RemoteBackend (remote.rs:450-510) and Routed (from remote.rs:696) override them. OnRuntime does not delegate them, but hosting.rs:239 wraps only Supervisor, so this is not a BUG. The split would touch callers in crates/overlord/src/node/** and cli/node.rs, which sec-node-hardening holds (deferred), so it cannot be fixed safely now.
- **Impact**: Every session host has to carry node concerns, and a node-less host answers node questions with runtime refusals instead of a type the compiler checks. This is round-1 design-orch-5, still present now that rpc/backend.rs is free.
- **Refactor direction**: Split the node methods into a `NodePlacement` trait implemented by RemoteBackend and Routed. Expose it from Backend as `fn nodes_api(&self) -> Option<&dyn NodePlacement>` (None by default), so callers that already treat 'no node' as None or refused keep that behaviour.
- **Severity & priority**: Medium · priority 25 · confidence 0.85
- **Status**: deferred: sec-node-hardening

### `r3-arch-api-3` — Hidden second composition root / God object: the HTTP layer builds and owns daemon subsystems and runs boot side effects

- **Category**: Architecture coherence
- **Pattern**: Hidden second composition root / God object: the HTTP layer builds and owns daemon subsystems and runs boot side effects
- **Location**: crates/overlord/src/api/mod.rs: ApiDeps (l.~107-150, 22 fields), ApiDeps::new (l.~163-227), daemon_app (l.351-371); daemon/mod.rs:294-310,635-696
- **Evidence**: ApiDeps::new constructs Terminals (with pty, orphan ledger, host process exec), Plugins, McpProbes, McpLogins, the GitHub token source and a Lavish instance; daemon_app then overwrites deps.lavish with the daemon's own Lavish (so the one built in new is discarded), calls token::ensure_api_token and crate::cli::enroll::enroll_host (a CLI-module boot side effect), and returns Arc<Terminals> as a second tuple value so the daemon can reap_orphans/close_all it (daemon/mod.rs:642,691,696). ApiDeps holds 22 dependencies spanning db, swarm, rpc, web auth, lavish, plugins, vigie generation, MCP probes/logins/analytics, terminals, node links and GitHub tokens, while daemon/compose.rs is documented as 'The daemon's composition root'.
- **Verification**: ApiDeps::new builds Lavish (api/mod.rs:175), McpProbes and McpLogins (177-181), Plugins (187), Terminals (188) and the GitHub token source (199). daemon_app (api/mod.rs:351-371) then replaces deps.lavish with the daemon's own Lavish, so the one built in new is discarded; it also runs token::ensure_api_token and cli::enroll::enroll_host, and returns Terminals as a second tuple value. The defect sits in api/mod.rs and daemon/mod.rs, both off-limits (server-chrome-live-view; sec-node-hardening and touch-id-prompt-text), so it cannot be fixed this round.
- **Impact**: Lifecycle of subsystems (terminals, MCP logins) is decided inside the router builder rather than the daemon's composition root; adding a subsystem means editing ApiDeps, ApiDeps::new, daemon_app's signature and the daemon's api_router, and objects are built twice.
- **Refactor direction**: Build Terminals, Plugins, McpProbes/Logins, Lavish and the token source in daemon/compose.rs (or daemon::runtime) and pass them into ApiDeps; move ensure_api_token/enroll_host into the daemon boot sequence; let daemon_app return only the Router. Keep ApiDeps::new as the test default builder.
- **Severity & priority**: Medium · priority 20 · confidence 0.9
- **Status**: deferred: sec-node-hardening, server-chrome-live-view, touch-id-prompt-text

### `r3-clarity-rustlib-1` — Magic strings: stringly-typed namespace keys for the expansion-recursion set and the written-alias map (r2-clarity-rustlib-3, still present; guard/** now free)

- **Category**: Code clarity
- **Pattern**: Magic strings: stringly-typed namespace keys for the expansion-recursion set and the written-alias map (r2-clarity-rustlib-3, still present; guard/** now free)
- **Location**: crates/overlord-core/src/guard/rules/dispatch.rs:534 (format!("alias:{head}")), :559 (format!("fn:{head}")); guard/rules/gh.rs:97,152,204 (format!("gh:…")); guard/rules/git.rs:400,437,600 (format!("git:…")); consumed by Ctx::expanding (context.rs:213, BTreeSet<String>) and Ctx::aliases_written (context.rs:200, BTreeMap<String,String>); deeper() inserts the key verbatim (context.rs:318-320)
- **Evidence**: Eight hand-built format! keys in three files. The same gh:/git: string both marks recursion in ctx.expanding (passed to deeper(&c, Some(key.as_str()), None) at git.rs:402) and indexes aliases_written (git.rs:437, 600-615; gh.rs:152, 204). The prefix scheme is visible to neither type: expanding is a plain BTreeSet<String> and deeper(name: Option<&str>) takes any string.
- **Verification**: Eight hand-built keys exist as cited: dispatch.rs:534,559, gh.rs:97,152,204 and git.rs:400,437,600. They feed Ctx::expanding (BTreeSet<String>, context.rs:213), Ctx::aliases_written (context.rs:200) and deeper(), which inserts the key verbatim (context.rs:318-320). The risk is real but the keys are consistent today, so this is clarity friction rather than duplicated logic: medium is overstated. guard/mod.rs:610,615 builds these collections with BTreeMap::new() and BTreeSet::new(), so an enum key type is inferred there, and the fix stays inside free files.
- **Impact**: A misspelled prefix at one site compiles and silently disables the self-expansion check or misses a written alias, changing guard verdicts in the security checker; the coupling between four namespaces and two maps is invisible.
- **Refactor direction**: Introduce enum DefKey { ShellAlias(String), Function(String), GitAlias(String), GhAlias(String) } (Ord, Clone); type expanding as BTreeSet<DefKey>, aliases_written as BTreeMap<DefKey,String>, deeper(name: Option<DefKey>); build keys only via the variants. Behaviour-preserving.
- **Severity & priority**: Low · priority 55 · confidence 0.9
- **Status**: fixed

### `r3-design-api-1` — Duplicated logic (DRY): crate::locks::lock bypassed in the newly free api slice

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): crate::locks::lock bypassed in the newly free api slice
- **Location**: crates/overlord/src/rpc/supervisor/mod.rs:395 fn lock<T>; crates/overlord/src/isolation/spawner.rs:245 fn lock<T>; inline sites: session_host.rs:253,270,364; api/mod.rs:231; api/auth/limits.rs:45,73; api/dismissals.rs:18; api/routes/reads.rs:206,222; api/routes/setup.rs:58,137; api/session_auth.rs:111; api/stream.rs:160; api/web.rs:36,41; cli/mod.rs:303,678; cli/supervisor.rs:24; isolation/session.rs:288,583
- **Evidence**: locks.rs:1-8 declares `lock` as 'The crate's one way to take a std mutex' (body `mutex.lock().unwrap_or_else(PoisonError::into_inner)`). rpc/supervisor/mod.rs:395-397 and isolation/spawner.rs:245-247 re-declare a private generic `lock<T>` with the identical body, and rg finds 19 more inline copies of `.lock().unwrap_or_else(PoisonError::into_inner)` across 12 files of this slice. Rounds 1-2 converged the daemon slice on locks::lock; these files were off-limits then and are free now.
- **Verification**: locks.rs:6-8 defines the crate-wide `lock` helper. rpc/supervisor/mod.rs:395 and isolation/spawner.rs:245 re-declare it with the same body, as does rpc/hosting.rs:173, a third copy not cited. Inline `.lock().unwrap_or_else(PoisonError::into_inner)` remains at session_host.rs:253,270,364, api/auth/limits.rs:45,73, dismissals.rs:18, routes/reads.rs:206,222, routes/setup.rs:58,137, session_auth.rs:111, stream.rs:160, web.rs:36,41, cli/mod.rs:303,678, cli/supervisor.rs:24 and isolation/session.rs:288,583. Each copy is a one-expression idiom, so this is low severity, not medium. api/mod.rs:231 is off-limits (server-chrome-live-view) and must be left alone; every other site can switch to locks::lock with identical behaviour.
- **Impact**: Two private copies of the crate-wide poison policy plus 19 inline spellings: a change to the policy (e.g. logging a poisoned lock) has to be made in 14 files, and readers meet three spellings of one concept.
- **Refactor direction**: Delete the private `lock` fns in rpc/supervisor/mod.rs and isolation/spawner.rs, `use crate::locks::lock`, and replace each inline `.lock().unwrap_or_else(PoisonError::into_inner)` with `lock(&m)`; drop the now-unused PoisonError imports. Behaviour identical.
- **Severity & priority**: Low · priority 55 · confidence 0.95
- **Status**: fixed (api/mod.rs skipped: off-limits, server-chrome-live-view)

### `r3-react-core-1` — RC-01 impure render: Date.now() read in a component body where the shared clock hook exists

- **Category**: react-core
- **Pattern**: RC-01 impure render: Date.now() read in a component body where the shared clock hook exists
- **Location**: web/src/features/settings/roles/PartHistory.tsx SavedAt (lines ~85-92)
- **Evidence**: SavedAt renders `{agoOrDay(ms, Date.now())}` directly in the component body. packages/core/src/now.ts:1-7 documents that reading Date.now() in a component makes render impure and makes the React Compiler bail out, and provides useNow()/useNowEvery(stepMs) (now.ts:40,52) for this case. Sibling relative-time renders already use it: features/asks/AskRow.tsx:36 and features/brief/Brief.tsx:34 (`useNowEvery(AGE_STEP_MS)`), features/asks/AskDialog.tsx:279.
- **Verification**: web/src/features/settings/roles/PartHistory.tsx:90 renders agoOrDay(ms, Date.now()) in the body of SavedAt. About ten siblings use useNowEvery(AGE_STEP_MS) instead (AskRow.tsx:36, Brief.tsx:34, Centre.tsx:161, StateChip.tsx:70). A minor BUG: the '2h ago' label never advances while mounted and makes render impure. This is a single-component inconsistency, so low rather than medium. The fix is a one-line hook swap; the only behaviour change is the intended one, the label ticking.
- **Impact**: The '2h ago' label is computed from a clock read during render. It never advances while the history list stays mounted, unless something unrelated re-renders it. It also breaks the project's one-clock rule, so two ages on the same page can disagree, and the compiler cannot treat the component as pure.
- **Refactor direction**: Read the time with `const now = useNowEvery(AGE_STEP_MS);` in SavedAt (or have the list pass it in) and call `agoOrDay(ms, now)`. This is the pattern AskRow and Brief already use.
- **Severity & priority**: Low · priority 55 · confidence 0.9
- **Status**: ticket: quality-r3-minor-bugs (fix changes behaviour: the label starts ticking)

### `r3-design-api-4` — Duplicated logic (DRY): session-name percent-encoding implemented twice

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): session-name percent-encoding implemented twice
- **Location**: crates/overlord/src/rpc/supervisor/tmpdir.rs:37-48 encoded; crates/overlord/src/isolation/session.rs:123-135 pub fn encoded
- **Evidence**: Two functions both named `encoded` with byte-identical bodies: keep `[A-Za-z0-9_-]`, write every other byte as `%{byte:02X}`. isolation/session.rs's copy is already `pub`, yet tmpdir.rs keeps a private duplicate.
- **Verification**: rpc/supervisor/tmpdir.rs:39-48 has a private `encoded` that is byte-identical to the public isolation/session.rs:124-135 `encoded`: it keeps [A-Za-z0-9_-] and writes every other byte as %XX. Both files are free, and calling the public function keeps the output identical. Keep tmpdir's doc note about the REMOVING_PREFIX invariant at the call site.
- **Impact**: Two copies of how a session name becomes a file-system name; if one changes its safe set, the tmpdir and the isolation home of the same session diverge in naming.
- **Refactor direction**: Delete tmpdir.rs's private `encoded` and call `crate::isolation::session::encoded` (or move the one copy to a neutral module both import).
- **Severity & priority**: Low · priority 50 · confidence 0.95
- **Status**: fixed

### `r3-design-api-5` — Duplicated logic (DRY): Keyed construction repeated across CLI modules

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): Keyed construction repeated across CLI modules
- **Location**: crates/overlord/src/cli/mod.rs:285-305 pub(crate) struct Keyed + Keyed::of/db; crates/overlord/src/cli/vigie.rs:56-77 struct Keyed + Keyed::of/db
- **Evidence**: cli/vigie.rs re-declares a private `Keyed { db: Arc<Mutex<Db>>, key, caller }` with the same `of(ctx)` body (take_db, key, Arc::new(Mutex::new(db)), ctx.caller()) and the same `db()` accessor as the pub(crate) `Keyed` in cli/mod.rs, which exists to be shared. (cli/lifecycle.rs:63-77 has a third `Keyed` holding a Swarm instead of the db, a legitimate variant.)
- **Verification**: cli/vigie.rs:57-77 re-declares Keyed with the same fields, `of` body and `db` accessor as the pub(crate) Keyed in cli/mod.rs:285-305; the only difference is that db() calls locks::lock instead of the inline spelling, with identical behaviour. vigie.rs can `use super::Keyed`, and neither file is off-limits.
- **Impact**: Two copies of the same verb-context type; a field added to cli::Keyed is missed in vigie.rs, and the name `Keyed` resolves to different types per module.
- **Refactor direction**: Delete vigie.rs's Keyed and `use super::Keyed` (cli::Keyed is already pub(crate)); behaviour identical.
- **Severity & priority**: Low · priority 50 · confidence 0.9
- **Status**: fixed

### `r3-arch-web-4` — Circular dependency artifacts<->plugins through misplaced shared pieces (theme hook in artifacts, sandbox frame in plugins)

- **Category**: Architecture coherence
- **Pattern**: Circular dependency artifacts<->plugins through misplaced shared pieces (theme hook in artifacts, sandbox frame in plugins)
- **Location**: web/src/features/artifacts/useScheme.ts (useScheme) imported by features/plugins/PluginFrame.tsx:39; web/src/features/plugins/SandboxFrame.tsx (SandboxFrame, FrameKey) imported by features/artifacts/ArtifactFrameView.tsx:23
- **Evidence**: useScheme only wraps next-themes' useTheme to resolve the app's colour scheme; it has nothing artifact-specific, and PluginFrame already imports its other theme input from features/theme/colourTheme (line 41). SandboxFrame is the generic sandboxed-iframe host both features draw into. Each feature thus owns one piece the other needs, closing a cycle.
- **Verification**: plugins/PluginFrame.tsx:39 imports artifacts/useScheme, a generic next-themes wrapper with nothing artifact-specific (useScheme.ts). artifacts/ArtifactFrameView.tsx:23 imports plugins/SandboxFrame, so the cycle exists. The fix is a pure file move plus import updates, including the READY_MS imports in the test files. Not a behaviour bug.
- **Impact**: Neither feature can change or be tested alone; the next sandboxed surface has to import from both features to get a themed frame.
- **Refactor direction**: Move useScheme to features/theme (beside useColourThemes) and SandboxFrame to components/ (e.g. components/SandboxFrame.tsx); artifacts and plugins then both depend downward only.
- **Severity & priority**: Low · priority 45 · confidence 0.9
- **Status**: fixed

### `r3-arch-web-5` — Circular dependency asks<->chat through a chat-owned picture component

- **Category**: Architecture coherence
- **Pattern**: Circular dependency asks<->chat through a chat-owned picture component
- **Location**: web/src/features/asks/AskControl.tsx:17 (imports ChatImage from features/chat/ChatImage, used at 217, 388); back-edges features/chat/AskCard.tsx (asks/AskControl, asks/AskDialog), features/chat/OwnerAsks.tsx (asks/AskRow, asks/NeedsBand)
- **Evidence**: asks was extracted as a shared feature in round 2 (r2-arch-web-4) so chat and home could use it, but AskControl still imports chat's ChatImage, a 12-line wrapper over components/ImageViewer's ViewableImage, reintroducing a chat<->asks cycle.
- **Verification**: asks/AskControl.tsx:17 imports ChatImage from chat/ChatImage.tsx, a generic ViewableImage thumbnail. chat/AskCard.tsx:11-12 and chat/OwnerAsks.tsx:7-8 import asks, so the chat<->asks cycle is real. Moving ChatImage and ImageStrip into components/ is trivial and behaviour-preserving; numbered() could move with them or stay in chat. Not a behaviour bug.
- **Impact**: asks cannot be used or tested without pulling in the chat feature, undoing the purpose of its extraction.
- **Refactor direction**: Move ChatImage/ImageStrip (generic 'picture as viewable thumbnail') into components/ beside ImageViewer, e.g. components/ImageThumb.tsx, and import it from both chat and asks.
- **Severity & priority**: Low · priority 45 · confidence 0.9
- **Status**: fixed

### `r3-clarity-api-2` — Misleading names: inherent methods shadow Probe trait methods of the same name with a different signature

- **Category**: Code clarity
- **Pattern**: Misleading names: inherent methods shadow Probe trait methods of the same name with a different signature
- **Location**: crates/overlord/src/guard/host.rs:340 protected_push(key,repo,branch)->bool, 351 renumber_push(key,..)->bool, 363 record_protected_push(key,..)->Option<bool> vs Probe impl 532-548 protected_push(repo,branch)->Result<bool>, renumber_push, record_protected_push(..)->Result<()>
- **Evidence**: Inside `impl Probe for HostProbe`, `self.record_protected_push(key, repo, branch)` (line ~546) silently resolves to the inherent method because inherent methods take precedence. The inherent and trait methods share a name but differ in arity and return type. The inherent `record_protected_push` returns Option<bool>, and its only caller discards the result. The free fns `read_file`, `file_kind`, `git_aliases` and `repo_form` also share names with the trait methods that wrap them.
- **Verification**: The inherent HostProbe::protected_push(key,repo,branch)->bool, renumber_push and record_protected_push(..)->Option<bool> (crates/overlord/src/guard/host.rs:340,351,362) share names with the Probe trait methods implemented at :532-550. Inside those impls, self.protected_push(key, ..) binds to the inherent method by precedence. The Option<bool> from record_protected_push is discarded at :547. Renaming these private inherent methods and returning () is local to host.rs (not off-limits) and preserves behaviour.
- **Impact**: You cannot tell from a call site which layer runs, the overlordd round-trip or the trait contract. Changing either signature can rebind a call to the other method without an obvious error. The unused Option<bool> suggests a result that something checks, but nothing does.
- **Refactor direction**: Name the inherent overlordd calls after what they do (`fetch_push_permission`, `fetch_renumber_permission`, `send_push_record`), and make `send_push_record` return () because its result is never read. Trait methods then delegate to visibly different names.
- **Severity & priority**: Low · priority 45 · confidence 0.85
- **Status**: fixed

### `r3-clarity-rustlib-6` — Magic strings: 'program missing' read back by matching error-message prefixes (round-1 clarity-rustlib-2, still present; exec.rs now free)

- **Category**: Code clarity
- **Pattern**: Magic strings: 'program missing' read back by matching error-message prefixes (round-1 clarity-rustlib-2, still present; exec.rs now free)
- **Location**: crates/overlord-core/src/exec.rs:226-231 Ran::program_missing vs 334-347 spawn_error
- **Evidence**: program_missing returns `self.code == 127 && (self.err.starts_with("Executable not found") || self.err.starts_with("ENOENT:"))`; those prefixes are the messages spawn_error formats 110 lines later (`format!("Executable not found in $PATH: \"{program}\"")`, `format!("ENOENT: no such file or directory, posix_spawn '{program}'")`). Nothing ties the two literal sets together.
- **Verification**: program_missing (exec.rs:228-231) tests code==127 together with the err prefixes 'Executable not found' and 'ENOENT:'. Those prefixes are the messages spawn_error formats at exec.rs:334-347, and no constant ties the two together. Sharing named prefix constants changes neither output nor error text, and exec.rs is free.
- **Impact**: Rewording a user-facing spawn message silently flips program_missing to false, so callers treat a missing binary as a program that ran and failed (tests pin it today, so the break would be caught, but the coupling is invisible from either function).
- **Refactor direction**: Share the two prefixes as named constants used by spawn_error and program_missing, or better record the spawn-failure kind as a typed field on Ran set in cannot_start so program_missing stops parsing text (fixtures that build Ran from text, e.g. overlord model tests, would set the field).
- **Severity & priority**: Low · priority 45 · confidence 0.9
- **Status**: fixed

### `r3-dead-orch-2` — Constant-valued parameter: `record: bool` is false at every call site; the Record path goes through alerts_now directly

- **Category**: Dead code
- **Pattern**: Constant-valued parameter: `record: bool` is false at every call site; the Record path goes through alerts_now directly
- **Location**: crates/overlord/src/swarm/alerts.rs current_alerts (l.626-638)
- **Evidence**: `rg -n -w current_alerts crates` finds 5 calls: api/routes/panel.rs:1470, api/routes/reads.rs:83, tests/passes.rs:1409, :1561 and :1571. All five pass `false`. The only `PaneRead::Record` caller is alerts.rs:830 `alerts_now(s, key, now, PaneRead::Record)`, which bypasses current_alerts. So the `if record { PaneRead::Record }` branch at l.632-633 never runs, and the doc comment at l.624 describes a mode no caller uses.
- **Verification**: current_alerts (swarm/alerts.rs:626-638) is called only from api/routes/panel.rs:1470, api/routes/reads.rs:83 and tests/passes.rs:1409/1561/1571, and every call passes record=false. So the PaneRead::Record branch at l.632-633 is dead. Dropping the bool and calling alerts_now with PaneRead::ReadOnly keeps behaviour unchanged, and none of these files is off-limits.
- **Impact**: Two ways to pick the pane-read mode, a bool and the PaneRead enum, of which the bool has a dead `true` branch. API readers seem able to record pane reads when they never do, and anyone tracing who writes pane-read marks has to rule this path out by hand.
- **Refactor direction**: Drop the `record` parameter and make current_alerts call `alerts_now(s, key, now, PaneRead::ReadOnly)`, or have the two API readers call alerts_now with PaneRead::ReadOnly and delete the wrapper. Update the three test calls. Behaviour is unchanged.
- **Severity & priority**: Low · priority 45 · confidence 0.95
- **Status**: partly fixed: current_alerts itself stays (#[cfg(test)]) because tests/passes.rs (held: github-app-overlordd) calls it with the bool

### `r3-dead-orch-3` — Constant-valued parameter: `slug: Option<&str>` is None at every call site, so its filter branch is dead

- **Category**: Dead code
- **Pattern**: Constant-valued parameter: `slug: Option<&str>` is None at every call site, so its filter branch is dead
- **Location**: crates/overlord/src/swarm/alerts.rs open_alerts (l.199-221)
- **Evidence**: `rg -n -w open_alerts crates` finds alerts.rs:668 `open_alerts(&db, key, None)`, swarm/table.rs:147 `open_alerts(db, key, None)` and tests/stagnation.rs:219 `open_alerts(…, KEY, None)`. Every caller, the tests included, passes None. As a result, the `AND slug=?2` fragment (l.204) and the `Some(slug) => stmt.query_map([key, slug], map)` arm (l.217) never run, and the doc line 'slug narrows it to one ticket' describes an unused mode.
- **Verification**: open_alerts (swarm/alerts.rs:199-221) is called at alerts.rs:668, swarm/table.rs:147 and tests/stagnation.rs:219, always with slug=None. So the 'AND slug=?2' fragment (l.204) and the Some(slug) query_map arm (l.217) never run. Removing the parameter with a fixed SQL string gives identical results, and none of these files is off-limits.
- **Impact**: The SQL is built with format! only because of a branch nothing takes, and there are two query_map arms where one would do. The signature suggests per-ticket alert reads that no code path makes.
- **Refactor direction**: Remove the `slug` parameter, use a static SQL string with `kinds_sql()` spliced in as now, keep the single `query_map([key], map)`, and update the three callers. Behaviour is unchanged.
- **Severity & priority**: Low · priority 45 · confidence 0.95
- **Status**: fixed

### `r3-design-orch-1` — Duplicated logic (DRY): the same 'stored seconds setting as f64' helper copied in four modules

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): the same 'stored seconds setting as f64' helper copied in four modules
- **Location**: crates/overlord/src/swarm/hung.rs fn seconds (L79-81); crates/overlord/src/swarm/reconcile.rs fn seconds (L88-90); crates/overlord/src/merge/callable.rs fn seconds (L48-50); crates/overlord/src/orchestrator/keep.rs (L65)
- **Evidence**: Each module has a private `fn seconds(db: &Db, key: &str, id: &str, fallback: i64) -> Result<f64, Error> { Ok(stored_int(db, key, id, fallback)? as f64) }`, each with its own copy of the `#[allow(clippy::as_conversions, clippy::cast_precision_loss, reason = ...)]` attribute and a reason string that differs per copy. supervisor/stagnation.rs:78 and supervisor/tickets.rs:704 write the minutes variant (`.max(1) as f64 * 60.0`) inline as well.
- **Verification**: The same one-line `fn seconds` wrapping `stored_int(..)? as f64`, each with its own as_conversions/cast_precision_loss allow and reason string, appears at swarm/hung.rs:79, swarm/reconcile.rs:88, merge/callable.rs:48 and orchestrator/keep.rs:64. keep.rs already exports it pub(crate). The duplication is real but each copy is a single trivial line, so the severity drops to low. Fix: have the three private copies call keep::seconds, or move it next to stored_int in store/stored.rs (free; config/stored.rs is off-limits but is not where stored_int lives).
- **Impact**: One conversion rule (a stored whole-number setting read as f64 seconds) is written in four places with four lint exemptions. A change to how settings are read, such as clamping or a different fallback, has to be made in every copy.
- **Refactor direction**: Add one `stored_seconds(db, key, id, fallback) -> Result<f64, Error>` (and, if wanted, `stored_minutes_as_seconds`) next to `stored_int` in crate::config::stored, carrying the single lint exemption. Replace the four private copies with it. Behaviour does not change.
- **Severity & priority**: Low · priority 45 · confidence 0.95
- **Status**: fixed

### `r3-react-arch-1` — Rule 3: a resource that has a query-options factory (vocabQuery) is rebuilt inline in two web files

- **Category**: react-architecture
- **Pattern**: Rule 3: a resource that has a query-options factory (vocabQuery) is rebuilt inline in two web files
- **Location**: web/src/routes/__root.tsx:27-31 (Root, `vocab` useQuery); web/src/features/artifacts/ArtifactPanel.tsx:73-77 (ArtifactPanel, `vocab` useQuery)
- **Evidence**: packages/core/src/vocab.ts:36-38 defines the factory `vocabQuery(project) = queryOptions({ ...snapshotQuery(project), select: (snapshot) => snapshot.vocab })`. routes/_authed/index.tsx:68 (`useQuery(vocabQuery(project))`) and packages/core/src/chat/useTicketWord.ts:9 (`useQuery({ ...vocabQuery(project), enabled: false })`) use it. But __root.tsx:27-31 and ArtifactPanel.tsx:73-77 each spell out the same options by hand: `useQuery({ ...snapshotQuery(project), enabled: false, select: (snapshot) => snapshot.vocab })`. That gives three spellings of one cache read: the factory, the factory with enabled:false, and two inline copies.
- **Verification**: packages/core/src/vocab.ts:36-38 defines vocabQuery(project) = queryOptions({...snapshotQuery(project), select: s => s.vocab}), used at routes/_authed/index.tsx:68, yet web/src/routes/__root.tsx:27-31 and web/src/features/artifacts/ArtifactPanel.tsx:73-77 respell the same options inline with enabled:false. Neither file is in held3.tsv or the off-limits patterns. Replacing each with useQuery({...vocabQuery(project), enabled: false}).data keeps the same key, select and passive behaviour; the snapshotQuery imports in both files become unused (ArtifactPanel already imports from @overlord/core/vocab). Not a BUG, just duplicated query spelling; low severity is right.
- **Impact**: The rule for reading the words (which key, which select) now lives in three places. If vocabQuery changes, for example to a stable select function, to a select that merges defaults, or to the vocab's own endpoint/key, the two inline copies silently keep the old shape. The title of every page (__root) and the artifact panel would then drift from the other readers.
- **Refactor direction**: Replace both inline options objects with `useQuery({ ...vocabQuery(project), enabled: false }).data`, as useTicketWord.ts:9 already does, and drop the then-unused snapshotQuery import in those two files. The behaviour is the same: same key, same select, still passive.
- **Severity & priority**: Low · priority 45 · confidence 0.95
- **Status**: fixed

### `r3-arch-orch-4` — Misplaced module: a pure filesystem utility nested in rpc::supervisor and reached from swarm

- **Category**: Architecture coherence
- **Pattern**: Misplaced module: a pure filesystem utility nested in rpc::supervisor and reached from swarm
- **Location**: crates/overlord/src/rpc/supervisor/trim.rs (whole module); swarm/retire_on_close.rs:25,129-130
- **Evidence**: rpc/supervisor/trim.rs (the CACHEDIR.TAG build-output trimmer) imports only std (l.11-15) and has no RPC or supervisor state. swarm/retire_on_close.rs imports crate::rpc::supervisor::trim::{self, Descend} and calls trim::home_allowed/trim::trim(path, Descend::OwnTree) when it keeps a dirty worktree. So the ticket-close hook in swarm depends on the supervisor RPC module for a disk helper.
- **Verification**: rpc/supervisor/trim.rs imports only std (lines 11-15). swarm/retire_on_close.rs:25,129-130 reaches into crate::rpc::supervisor::trim for home_allowed and trim. The other users are supervisor/hibernate.rs:17, supervisor/mod.rs:37 and two test files, none of them off-limits. Moving the module and re-pointing these imports is a pure path change.
- **Impact**: swarm -> rpc::supervisor is a dependency on an RPC subsystem's internals for a non-RPC concern. Anyone looking for the disk-trim policy will not look under rpc/supervisor, and a supervisor refactor has to keep swarm compiling.
- **Refactor direction**: Move trim.rs to a neutral top-level module (e.g. crate::trim or crate::disk::trim) used by both rpc/supervisor/hibernate.rs and swarm/retire_on_close.rs. No behaviour change.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `r3-arch-rustlib-4` — Test double shipped in the production library (re-report, round-1 arch-rustlib-6 partly fixed; exec.rs now free)

- **Category**: Architecture coherence
- **Pattern**: Test double shipped in the production library (re-report, round-1 arch-rustlib-6 partly fixed; exec.rs now free)
- **Location**: crates/overlord-core/src/exec.rs: FakeExec l.700-~760; crates/overlord-core/src/lib.rs: pub use exec::{Exec, FakeExec, RealExec}
- **Evidence**: FakeClock is gated behind the `fakes` feature (clock.rs:97-111, lib.rs #[cfg(any(test, feature = "fakes"))]), but FakeExec ('Records every call, so a test can prove what ran') is pub, compiled unconditionally and re-exported at the crate root. Cargo.toml's `fakes` feature doc says it exists so 'no shipped binary compiles' the test doubles.
- **Verification**: exec.rs:703 defines FakeExec unconditionally and lib.rs:44 re-exports it. FakeClock sits behind #[cfg(any(test, feature = "fakes"))] (lib.rs:39-40), and Cargo.toml:17 says `fakes` exists so no shipped binary compiles test doubles. overlord already enables `fakes` in its dev-dependency (crates/overlord/Cargo.toml:118). Every overlord use I sampled sits in test modules; cli/mod.rs only mentions it in docs.
- **Impact**: Two conventions for the same kind of test double in one crate; FakeExec is part of the production API of every dependant, contradicting the crate's own feature contract.
- **Refactor direction**: Put FakeExec under the same #[cfg(any(test, feature = "fakes"))] gate as FakeClock (its users are dev-dependencies/test modules).
- **Severity & priority**: Low · priority 40 · confidence 0.75
- **Status**: fixed

### `r3-arch-web-6` — Circular dependency auth<->shell: shared gate frame and brand mark each owned by the other feature

- **Category**: Architecture coherence
- **Pattern**: Circular dependency auth<->shell: shared gate frame and brand mark each owned by the other feature
- **Location**: web/src/features/auth/Gate.tsx:13 (imports BrandMark, PRODUCT_NAME from features/shell/BrandZone); web/src/features/shell/Unreachable.tsx:7 (imports Gate from features/auth/Gate); also routes/sw-reset.tsx:3 uses auth/Gate
- **Evidence**: Gate is a generic full-page frame (used by LoginPage, EnrollPage, shell's Unreachable page and the sw-reset route), and BrandMark/PRODUCT_NAME are product identity; each lives in the feature that is not its only user, giving auth -> shell -> auth.
- **Verification**: auth/Gate.tsx:13 imports BrandMark and PRODUCT_NAME from shell/BrandZone, and shell/Unreachable.tsx:7 imports Gate. routes/sw-reset.tsx:3 also uses Gate, so the auth<->shell cycle holds. BrandZone and Unreachable are not in held3.tsv, which lists only shell/SidebarRailPanel.tsx and shell/shell.test.tsx. Moving Gate and the brand mark into components/ is a safe move. Not a behaviour bug.
- **Impact**: Changing the brand mark or the gate frame touches a feature that does not own the concept; the cycle forces auth and shell to load together.
- **Refactor direction**: Move Gate to components/page/Gate.tsx and BrandMark/PRODUCT_NAME to components/ (e.g. components/Brand.tsx); auth and shell both import downward.
- **Severity & priority**: Low · priority 40 · confidence 0.85
- **Status**: fixed

### `r3-clarity-rustlib-4` — Cryptic names: one-letter `c` context beside `ctx` in the same function, and `c: &Ctx` parameters where sibling rules use `ctx` (r2-clarity-rustlib-4, still present)

- **Category**: Code clarity
- **Pattern**: Cryptic names: one-letter `c` context beside `ctx` in the same function, and `c: &Ctx` parameters where sibling rules use `ctx` (r2-clarity-rustlib-4, still present)
- **Location**: crates/overlord-core/src/guard/rules/git.rs:362-422 git_handed (`let c = Ctx { cwd: cwd.clone(), ..ctx.clone() }` at 392), 455 subcommand(…, c: &Ctx<'_>, …), 489 secret_scan(kind, c: &Ctx<'_>)
- **Evidence**: git_handed holds ctx (the shell's, cwd unchanged; written at 397 ctx.remotes_written.set(true) and passed to record at 413) and c (git's own after -C, passed to deeper at 402, (c.run_text) at 405/408, split_words at 410, subcommand at 421). subcommand/secret_scan name the parameter c while every other rule module uses ctx.
- **Verification**: git.rs:392 binds `let c = Ctx { cwd: cwd.clone(), ..ctx.clone() }` alongside `ctx` in git_handed. ctx is written at git.rs:397 and passed to record at 413, while c goes to deeper at 402, run_text at 405/408 and subcommand at 421. subcommand (git.rs:455) and secret_scan (git.rs:489) take a parameter named c. Renaming c to git_ctx is a pure local rename inside a free file.
- **Impact**: Which context a line reads or writes (shell cwd vs git -C cwd) is the crux of the push/branch checks; a one-letter name hides it and breaks the one-name-per-concept convention.
- **Refactor direction**: Rename c to git_ctx in git_handed, subcommand and secret_scan; keep ctx for the shell's context.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `r3-clarity-web-2` — Magic number / string repeated: the row-flash hold time and its data attribute copied in two modules

- **Category**: Code clarity
- **Pattern**: Magic number / string repeated: the row-flash hold time and its data attribute copied in two modules
- **Location**: web/src/features/chat/Cited.tsx:31 (FLASH_HOLD_MS), :51-52 (showCited); web/src/features/chat/navigator/measureLog.ts:103 (FLASH_HOLD_MS), :114-115 (jumpTo)
- **Evidence**: Both files declare `const FLASH_HOLD_MS = 1600;` and both do `row.dataset["flash"] = ""; window.setTimeout(() => delete row.dataset["flash"], FLASH_HOLD_MS);`. The tint itself is the shared `FLASH` class exported from Cited.tsx (`data-flash:bg-primary/10`, duration-700), and Cited.tsx:30 explains 1600 must outlast that fade-in; measureLog.ts's copy has no such tie.
- **Verification**: Cited.tsx:31 and measureLog.ts:103 both declare FLASH_HOLD_MS=1600 and duplicate dataset[flash] set/delete (Cited.tsx:51-52, measureLog.ts:114-115). Shared flashRow helper is a pure extraction.
- **Impact**: Changing FLASH's duration-700 requires finding both hold constants; the `"flash"` dataset key is a stringly coupling to the class in a third place.
- **Refactor direction**: Export one `flashRow(row: HTMLElement)` (with FLASH_HOLD_MS) next to FLASH in Cited.tsx (or a small chat/flash.ts) and call it from showCited and jumpTo.
- **Severity & priority**: Low · priority 40 · confidence 0.95
- **Status**: fixed

### `r3-dead-orch-1` — Write-only field and column: Slot.phase_ts is set on every state change but nothing in production reads it

- **Category**: Dead code
- **Pattern**: Write-only field and column: Slot.phase_ts is set on every state change but nothing in production reads it
- **Location**: crates/overlord/src/merge/slots/rows.rs Slot.phase_ts (l.152), loaded at l.205/252; writers merge/slots/calls.rs l.78/94, merge/slots/transitions.rs l.90/147/153/233/354, merge/slots/settle.rs l.141, merge/train/rows.rs l.396, merge/land.rs l.1064/1123
- **Evidence**: Running `rg -n phase_ts crates` outside migrations.rs finds only SQL `SET phase_ts=…` writes, the row loader, struct literals that set it (`phase_ts: Some(now)` / `None`), and one read in a test: tests/merge_slots/calls.rs:691 `after.phase_ts`. No production code reads `.phase_ts`, and no query filters or orders by the column. `Slot` derives only Debug, Clone and PartialEq, not Serialize, so no API or JSON view exposes it either. Nothing in api/, cli/merge.rs, web/src or packages mentions phase_ts or phaseTs.
- **Verification**: Slot.phase_ts (merge/slots/rows.rs:152) is loaded at l.205/252 and stamped in calls.rs:78/94, transitions.rs:90/147/153/233/354, settle.rs:141 and train/rows.rs:396. Outside test files, the field is read only by the row loader at rows.rs:252; the only reader of the loaded value is the test assertion tests/merge_slots/calls.rs:691. No SQL filters or orders by the column, Slot is not Serialize, and web/src and packages have no phaseTs. Medium is overstated: this is one write-only field, so it is low. Removing the struct field and its SELECT column needs no edit to the off-limits land.rs, whose writes are raw SQL to the column, which can stay.
- **Impact**: Every new slot transition has to remember to stamp phase_ts. There are 9 SQL writes and 3 struct literals across 6 files, and readers can take it for a meaningful 'time in phase' signal that nothing uses. The only test that checks it pins a value no consumer depends on.
- **Refactor direction**: Remove the `phase_ts` field from `Slot`, its column from the SELECT in rows.rs, the struct-literal assignments and the `phase_ts=?` fragments in the UPDATE statements, and the assertion in tests/merge_slots/calls.rs. The column itself can stay in the table or go in a later migration. merge/land.rs (two writes) is held by github-app-overlordd, so remove its writes when that file is free. Behaviour is unchanged.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `r3-dead-orch-5` — Production pub item referenced only from a #[cfg(test)] module (not itself gated)

- **Category**: Dead code
- **Pattern**: Production pub item referenced only from a #[cfg(test)] module (not itself gated)
- **Location**: crates/overlord/src/store/task_links.rs link_of_task_pr (l.514-527)
- **Evidence**: `rg -n -w link_of_task_pr crates` finds the definition, and then only swarm/waiting_on.rs:773 (`use`) and :829 (call). Both sit inside the `#[cfg(test)] mod tests` that opens at waiting_on.rs:751. No production path calls it. In the same crate, merge/slots/reviews.rs:521-523 gates its test-only helper ask_review_of_pr with `#[cfg(test)]` and documents why.
- **Verification**: link_of_task_pr (store/task_links.rs:514-524) is used only at swarm/waiting_on.rs:773 and :829, both inside the #[cfg(test)] module that opens at waiting_on.rs:751. That matches the precedent at merge/slots/reviews.rs:522. Gating it with #[cfg(test)] changes no production behaviour.
- **Impact**: A SQL query is compiled into the overlord binary and reads as production API ('the link of task slug's pull request') with no production reader. It sits next to similar task_links queries that are live, so a reader looking for the right one has to check each.
- **Refactor direction**: Add `#[cfg(test)]` to link_of_task_pr, as reviews.rs does for ask_review_of_pr, or move it into tests/ support. Behaviour is unchanged.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `r3-dead-web-2` — Unused parameter carrying a dead branch: optional prop no caller passes

- **Category**: Dead code and unused artifacts
- **Pattern**: Unused parameter carrying a dead branch: optional prop no caller passes
- **Location**: web/src/features/settings/PartList.tsx: PartList `nested` (lines 7, 14, 19, 23)
- **Evidence**: Every <PartList> site passes only project/quietAsk/shown: SectionPane.tsx:47, SettingsPage.tsx:403, roles/RolesPane.tsx:163 and the test ScheduleRow.test.tsx:81. rg -w nested in web/src finds no PartList caller (the other hits are dropdown-menu.tsx:51, comments and stories text). The prop was carried over unchanged when round 1 moved PartList out of SettingsPage (d9f6c5f1c). The `nested ? "flex flex-col divide-y" : ROW_LIST` ternary always takes ROW_LIST.
- **Verification**: confirmed by the checker.
- **Impact**: The doc comment ('a bordered card unless `nested`, inside a row that already draws one') describes a layout that never renders, and the dead class string looks like a supported variant.
- **Refactor direction**: Drop the `nested` prop and its default, use `className={ROW_LIST}`, and trim the doc comment to the schedule-folding rule.
- **Severity & priority**: Low · priority 40 · confidence 
- **Status**: fixed

### `r3-design-orch-4` — Duplicated logic (DRY): HungOps and FallbackOps re-declare the same pane-status and recorded-session seam with identical production impls

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): HungOps and FallbackOps re-declare the same pane-status and recorded-session seam with identical production impls
- **Location**: crates/overlord/src/swarm/hung.rs trait HungOps (L249-256), impl for SwarmHung (L508-515); crates/overlord/src/swarm/fallback.rs trait FallbackOps (L303-313), impl for SwarmFallback (L820-827)
- **Evidence**: Both traits declare `fn status<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, Option<SessionPane>>` and `fn recorded(&self, db: &Db, key: &str, name: &str) -> Option<String>` with the same doc line ('The session `snapshot` recorded, for a pane that reports none.'). Both production impls are `host.status(pane)` and `session_file_of(db, key, name).ok().flatten()`. Both passes then combine them the same way: hung.rs:420-427 and fallback.rs:713-727 each run `ops.status(..).await.ok().flatten()` and then `pane_session(..).or_else(|| ops.recorded(&lock(db), ..))`.
- **Verification**: HungOps (swarm/hung.rs:249-256) and FallbackOps (swarm/fallback.rs:303-313) declare identical status/recorded methods with the same doc line. SwarmHung (hung.rs:508-515) and SwarmFallback (fallback.rs:820-827) implement them identically as host.status plus session_file_of(..).ok().flatten(). Both passes repeat the same sequence: status(..).ok().flatten(), the PROGRAM/pane_own filter, then pane_session(..).or_else(recorded) (hung.rs:420-427, fallback.rs:713-727). A shared supertrait plus helper in hung.rs or fallback.rs preserves behaviour.
- **Impact**: The rule for resolving the session file a pane runs (live pane first, recorded file second) is written twice, once in each pass and its seam. A change to it, such as preferring live_session_file_of, has to be made in both.
- **Refactor direction**: Pull a shared `PaneReader` trait (status and recorded) with one swarm impl and one `session_file_now(ops, db, key, name, pane)` helper. Make HungOps and FallbackOps extend it (`trait HungOps: PaneReader`) with only their own restart, resolve and move_to methods.
- **Severity & priority**: Low · priority 40 · confidence 0.92
- **Status**: fixed

### `r3-react-tooling-1` — Rule 9 (React 19 ref typing): a `panelRef` prop named to dodge `ref`, with the same hand-written ref-forwarding callback in two components

- **Category**: react-tooling
- **Pattern**: Rule 9 (React 19 ref typing): a `panelRef` prop named to dodge `ref`, with the same hand-written ref-forwarding callback in two components
- **Location**: web/src/features/inbox/TodoPanel.tsx: TodoPanel props `panelRef` (l.54, 63) and `ref` useCallback (l.72-82); web/src/features/sessions/TicketPanel.tsx: TicketPanel props `panelRef` (l.236, 250) and `ref` useCallback (l.266-276); callers InboxPage.tsx:257, TicketsPage.tsx:156
- **Evidence**: Both components take `readonly panelRef: Ref<HTMLElement>` and attach it to their root `<section>` through a byte-identical callback: `el?.focus(); if (typeof panelRef === "function") { panelRef(el); } else if (panelRef !== null) { panelRef.current = el; }`. On React 19.3 / @types/react 19.3, `ref` is an ordinary prop of a function component, so the `panelRef` name exists only to avoid the old special prop. The hand-written forwarding also drops the cleanup function that a React 19 callback ref may return: when the caller passes a callback ref, its return value is discarded, and React then calls it again with `null` instead of running the cleanup.
- **Verification**: Both panels take `panelRef: Ref<HTMLElement>` and attach it through a byte-identical focus-and-forward useCallback (web/src/features/inbox/TodoPanel.tsx:73-83, web/src/features/sessions/TicketPanel.tsx:266-276); the only callers pass an object ref (InboxPage.tsx:257, TicketsPage.tsx:156 `panelRef={peek}`). The duplication is real; the React 19 callback-cleanup point is latent only, since no caller passes a callback ref today. A shared helper plus renaming the prop to `ref` preserves behaviour for the object-ref callers.
- **Impact**: Two copies of a ref-merging routine that must stay in step. A reader of the call sites sees a custom prop name where the idiomatic `ref` would say the same thing. A future caller passing a cleanup-returning callback ref gets React 18 semantics without any warning.
- **Refactor direction**: Accept `ref?: Ref<HTMLElement>` as a normal prop in both panels and rename the call sites (`ref={peek}`). Move the focus-and-forward callback into one shared helper, e.g. `useFocusedRef(ref)` in web/src/lib, which returns the callback ref, calls `el?.focus()`, and forwards to an object or callback ref, returning the callback's cleanup when there is one. Behaviour for the existing object-ref callers (`peek`) is unchanged.
- **Severity & priority**: Low · priority 40 · confidence 0.9
- **Status**: fixed

### `r3-state-web-1` — Overly broad scope: per-document bridge state (topic subscriptions, follows) held once per screen while two plugin documents can be live

- **Category**: State management
- **Pattern**: Overly broad scope: per-document bridge state (topic subscriptions, follows) held once per screen while two plugin documents can be live
- **Location**: web/src/features/plugins/PluginFrame.tsx Screen: subscribed (line 193), follows (201-208), onMessage subscribe/follow branches (~250-266), onReady (~293-298); web/src/features/plugins/SandboxFrame.tsx livePages (19-22)
- **Evidence**: SandboxFrame keeps up to two live pages (livePages returns [shown, src] while a new src loads beside the one on show) and forwards messages and ready from any live page (onMessage doc: 'from any live page'). PluginFrame keeps one `subscribed` ref and one `follows` map for the whole screen, not per page `from`: a `subscribe` message from either page overwrites `subscribed.current`, and the loading page's ready runs `subscribed.current = new Set()` and `leaveFollows()`, closing the follows of the page still on show. A new src arrives when the 'plugin-dev:<id>' topic invalidates pluginFramesKey (packages/api/src/shell/changes.ts:60-62). The stream relay effect then filters events for the shown page by the subscriptions of whichever page wrote last.
- **Verification**: BUG: PluginFrame keeps one screen-wide `subscribed` ref and `follows` map (PluginFrame.tsx:195,202). onMessage and onReady ignore their `from` argument (PluginFrame.tsx:242,298). SandboxFrame forwards ready and messages from both live pages, the shown one and the loading one (SandboxFrame.tsx:20-22,99-121), and swaps only on the iframe load event (SandboxFrame.tsx:126-131). So a loading page that says ready closes the shown page's follows and empties its subscriptions, and a late subscribe from the old page can leak into the new page's relay filter after the swap. The window is transient and happens only on plugin-dev reloads, so it rates low, not medium. A per-src Map keyed by `from` preserves behaviour.
- **Impact**: During a dev-folder reload the shown page can lose its follows and receive topics filtered by the other document's subscriptions; the state's owner (a page) is not the state's scope (the screen), so the bridge's correctness depends on the swap timing in SandboxFrame. Not traced end to end in the browser; the window lasts from the new page's ready until onShown switches pages.
- **Refactor direction**: Key the bridge state by page: `subscribed` and `follows` as Map<src, …>, written with the `from` argument onMessage/onReady already receive; the relay reads the entry of `shown`, onReady clears only its own page's entry, and a page dropped from `pages` closes its own follows.
- **Severity & priority**: Low · priority 40 · confidence 0.8
- **Status**: ticket: quality-r3-minor-bugs (behaviour bug)

### `r3-dead-web-3` — Optional prop and branches reached only by a test (round-1 dead-web-3 remainder, still present)

- **Category**: Dead code and unused artifacts
- **Pattern**: Optional prop and branches reached only by a test (round-1 dead-web-3 remainder, still present)
- **Location**: web/src/features/sessions/StatusBadge.tsx: StatusBadge `wordy` (lines 37, 43, 49, 62, 74)
- **Evidence**: rg -w wordy over web/src and packages: only StatusBadge.tsx (37, 43, 49, 62, 74) and StatusBadge.test.tsx:13. None of the 5 production files that render StatusBadge passes it (for example StateChip.tsx:84 passes explained/narrow). Round 1 named this as 'the one real item' of dead-web-3 but it was not removed.
- **Verification**: confirmed by the checker.
- **Impact**: Two class-selection branches (`!wordy && "max-sm:px-2"`, `wordy ? undefined : hide`) and a doc clause describe a variant no screen uses.
- **Refactor direction**: Remove `wordy`, inline the `!wordy` branches as their always-true form, and delete the test case at StatusBadge.test.tsx:13.
- **Severity & priority**: Low · priority 38 · confidence 
- **Status**: fixed

### `r3-arch-api-4` — Leaky abstraction: host-file access policy coupled to HTTP status codes, re-implemented partially by the CLI

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: host-file access policy coupled to HTTP status codes, re-implemented partially by the CLI
- **Location**: crates/overlord/src/api/files.rs: FileError (l.61-92), image_roots (l.118), under (l.183), Readable (l.352-365); crates/overlord/src/cli/verbs.rs:14, doc_path (l.~200-224)
- **Evidence**: api/files.rs is 'The one way the web reads a file off the host' (roots, deny list of keys/tokens/db, descriptor read), but its refusal type carries axum StatusCode (FileError::Refused { status }) and converts straight into ApiError. Because the policy is HTTP-shaped, cli/verbs.rs doc_path imports only image_roots and under from crate::api::files and re-does the root check by hand (canonicalize, is_file, roots.any(under)), without the deny list Readable applies. image_roots (l.118-143) also reads the subjects (tickets) table by raw SQL ("SELECT worktree FROM subjects WHERE closed_ts IS NULL AND worktree IS NOT NULL", l.122) instead of the store::tickets API, the same leak round 2 fixed elsewhere (r2-arch-daemon-2).
- **Verification**: FileError::Refused carries an axum StatusCode (api/files.rs:61-92), and image_roots reads subjects by raw SQL (api/files.rs:122) although store/tickets.rs:70 open_worktrees_everywhere returns the same set: its extra '' filter and DISTINCT change nothing, because image_roots already drops non-absolute roots and deduplicates. cli/verbs.rs:204-224 doc_path repeats only the root filter, through image_roots and under. It only validates a path to pin; I did not trace whether the web read of a pinned file applies Readable's deny list, so the reviewer's security-divergence claim is not established and the severity is downgraded. The fix is behaviour-preserving if error texts stay identical.
- **Impact**: The security-relevant read policy has two implementations with different rules (CLI accepts a path under a root that the web deny list would refuse), and the CLI depends on the HTTP layer to get the roots.
- **Refactor direction**: Move the policy (roots, deny list, Readable) to a host_files module with a transport-neutral refusal enum; keep the StatusCode mapping in api (From<FileRefusal> for ApiError); make doc_path call the same Readable check instead of repeating the root filter. Read open worktrees through the store::tickets function instead of raw SQL.
- **Severity & priority**: Low · priority 35 · confidence 0.75
- **Status**: partly fixed: doc_path still repeats the root filter

### `r3-clarity-api-3` — Magic strings: plugin permission names typed twice, once as a free literal beside the PermissionKind enum

- **Category**: Code clarity
- **Pattern**: Magic strings: plugin permission names typed twice, once as a free literal beside the PermissionKind enum
- **Location**: crates/overlord/src/api/routes/plugin_v1.rs:292-1207 (18 `extensions(("x-overlord-permission" = json!("...")))` and the authorize(&call, Some(PermissionKind::..)) call in each handler); crates/overlord/src/plugins/permission.rs:129-176; tests/plugins.rs:1241 IMPLICIT
- **Evidence**: Each operation spells its permission twice: as a string in the utoipa extension (e.g. 'sessions.read' at 318) and as `PermissionKind::SessionsRead` at 327, which already has `as_str()` documented as 'the kind as ... x-overlord-permission write it'. The pseudo-kinds 'workspace.read', 'storage' and 'settings' (8 operations) exist in no enum. Their handlers call `authorize(&call, None)`, and the vocabulary is restated as a test-only `IMPLICIT` array.
- **Verification**: crates/overlord/src/api/routes/plugin_v1.rs has 18 x-overlord-permission json! literals (e.g. :318) that repeat PermissionKind::as_str values (plugins/permission.rs:160-176). The pseudo-kinds workspace.read, storage and settings exist only as literals plus the test-only IMPLICIT array (tests/plugins.rs:1242). There are 6 such operations (:292, 1019, 1053, 1082, 1118, 1139), not 8. Named consts for the implicit kinds are a behaviour-preserving fix that leaves the emitted OpenAPI unchanged. Whether utoipa extensions accept const expressions still needs checking.
- **Impact**: Adding or renaming a permission means editing the enum, the as_str match, every extension literal and the test array. Only an end-to-end test catches a mismatch, and the implicit permissions have no single definition a reader can find.
- **Refactor direction**: Give the implicit permissions a named home, e.g. an `ImplicitPermission` enum or consts next to PermissionKind, and use it in the handlers and the test. Where utoipa accepts a const expression, build the extension value from `PermissionKind::X.as_str()` / the consts.
- **Severity & priority**: Low · priority 35 · confidence 0.8
- **Status**: fixed

### `r3-clarity-daemon-6` — Magic strings: review request states spelled as SQL literals beside the RequestState enum

- **Category**: Code clarity
- **Pattern**: Magic strings: review request states spelled as SQL literals beside the RequestState enum
- **Location**: crates/overlord/src/reviewer/requests.rs: RequestState (21-38); SQL at 158, 366, 379, 392, 415, 503, 543, 665, 716, 832, 864, 871, 947; kind='merge' at 158, 366
- **Evidence**: RequestState {Waiting, Assigned, Closed} has from_db but no as_str; the same words are hand-typed 15 times in SQL, the open set `state != 'closed'` repeats at 158, 366, 379 and 864, and RequestKind::Merge is written as kind='merge'. Round 1 fixed this pattern for slots (SlotState::LIVE_SQL).
- **Verification**: RequestState (reviewer/requests.rs:21-38) has from_db but no as_str. The state literals are hand-typed in SQL at requests.rs:158, 366, 379, 392, 415, 503, 543, 665, 716, 832, 864, 871 and 947, with the open set state != 'closed' repeated at 158, 366, 379 and 864, and kind='merge' at 158, 244, 319 and 366. Formatting constants into the same SQL strings keeps the queries identical, and requests.rs is not held.
- **Impact**: Adding or renaming a state needs edits in from_db and every query, with no compile check; a typo silently matches nothing.
- **Refactor direction**: Add RequestState::as_str and an OPEN_SQL constant (and RequestKind::as_str), bind or format them into the queries; stored words unchanged.
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: fixed

### `r3-clarity-rustlib-2` — Misleading types: Option<Option<_>> tri-states encoding JavaScript's undefined/null distinction (r2-clarity-rustlib-2, still present)

- **Category**: Code clarity
- **Pattern**: Misleading types: Option<Option<_>> tri-states encoding JavaScript's undefined/null distinction (r2-clarity-rustlib-2, still present)
- **Location**: crates/overlord-core/src/guard/rules/dispatch.rs:523-533 expand_definition, 582-594 dispatch_unwrapped; guard/rules/gh.rs:91-96 aliased; guard/rules/programs.rs:503 unwrap, 801-804 extra_wrapper; guard/rules/context.rs:333-339 isolated(positional: Option<Option<Vec<String>>>)
- **Evidence**: Six signatures use Option<Option<_>>, four under #[expect(clippy::option_option, reason = "TS's three answers: no definition (`undefined`), one that passes (`null`), its verdict")]. dispatch.rs:597-602 decodes `let Some(unwrapped) = unwrap(..) else { return Ok(None) }; let Some(unwrapped) = unwrapped else { return Ok(Some(None)) };`. In isolated, None means 'inherit the parent's positional parameters' and Some(None) 'unknown' (callers isolated(ctx, Some(None)) at gh.rs:146, git.rs:611): the layers mean different things per function.
- **Verification**: Option<Option<_>> appears at dispatch.rs:533,594, gh.rs:96, programs.rs:503,804 and context.rs:335 (isolated). Four of those carry #[expect(clippy::option_option)] with reasons that cite the TS source. In isolated, None means inherit and Some(None) means unknown (context.rs:333-339), a different meaning from the other sites. Named enums are behaviour-preserving, and every site is in a free file.
- **Impact**: Swapping the two None layers silently changes whether a name is re-read as a plain command or treated as passed (a refusal path); every reader must decode a convention documented only by reference to a removed TS source.
- **Refactor direction**: Named enums per site, e.g. enum Expansion { NotDefined, Ran(Option<Hit>) }, enum Unwrapped { NotAWrapper, RunsNothing, Runs(Vec<String>) }, enum PositionalOf { Inherit, Unknown, Set(Vec<String>) }; match variants at call sites and drop the #[expect(clippy::option_option)] attributes. Behaviour unchanged.
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: fixed

### `r3-clarity-rustlib-7` — Magic number and misleading name: exit code 127 as an unnamed literal, and `cannot_start` used for failures after the child started (round-1 clarity-rustlib-1, still present)

- **Category**: Code clarity
- **Pattern**: Magic number and misleading name: exit code 127 as an unnamed literal, and `cannot_start` used for failures after the child started (round-1 clarity-rustlib-1, still present)
- **Location**: crates/overlord-core/src/exec.rs:229 (program_missing), 322-325 (cannot_start: Ran::code(127)), 565 and 580 (cannot_start(e) on child.try_wait()/child.wait() errors), 750 (FakeExec Ran::code(127)); crates/overlord-app/src/main.rs:35 (ExitCode::from(127))
- **Evidence**: 127 appears as a bare literal at four non-test sites in two crates, with the meaning 'command not found' stated only in a comment at 322. cannot_start ('A missing binary is a fact about this host') is also returned when try_wait/wait fails on a child that already spawned (565, 580, and the async path), so those runs report 127 and an error message as if the program never started.
- **Verification**: 127 appears as a bare literal at exec.rs:229,324,750 and overlord-app/src/main.rs:35. cannot_start (exec.rs:323-325) is also returned for try_wait and wait errors on an already-spawned child (exec.rs:565,580). Minor BUG: those runs report code 127, the 'command not found' code, for a child that started. program_missing still answers false because the err text differs. Naming the constant is behaviour-preserving; splitting the wait-error helper must keep code 127 and the same err text to preserve outputs.
- **Impact**: A reader cannot tell the 127 sites share one meaning, and the name cannot_start misdescribes the wait-failure exits; a caller distinguishing 'did not start' from 'failed while running' via code 127 gets the wrong answer for those paths.
- **Refactor direction**: Name const COMMAND_NOT_FOUND: i32 = 127 (shared by exec.rs and overlord-app); rename cannot_start to failed_run (or split: cannot_start for spawn/empty-argv, a separate helper for wait errors) so the name matches every call site. Behaviour-preserving.
- **Severity & priority**: Low · priority 35 · confidence 0.8
- **Status**: fixed (constant named only)

### `r3-clarity-web-3` — Magic string repeated across modules: the navigator anchor attribute

- **Category**: Code clarity
- **Pattern**: Magic string repeated across modules: the navigator anchor attribute
- **Location**: web/src/features/chat/Transcript.tsx:205, 338-339, 368-369; web/src/features/chat/navigator/measureLog.ts:24-25, 107
- **Evidence**: `"[data-nav-key]"` / `dataset["navKey"]` / `data-nav-key=` appear as raw literals 3 times in Transcript.tsx and 3 times in measureLog.ts; the same codebase names its markdown anchor attribute through a constant (`ANCHOR_ATTR` from @overlord/core/markdown/headings, used in components/Markdown.tsx:56).
- **Verification**: [data-nav-key]/navKey literals recur in Transcript.tsx:205,338-339,368-369 and measureLog.ts:24-25,107. A NAV_KEY_ATTR constant is straightforward.
- **Impact**: A rename of the attribute silently breaks the navigator's measuring and jump (querySelector just returns nothing); the two modules agree only by string.
- **Refactor direction**: Declare `NAV_KEY_ATTR = "data-nav-key"` once (in navigator/measureLog.ts, which documents it) and use it in Transcript's Anchored and selectors, as ANCHOR_ATTR is used.
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: fixed

### `r3-complex-api-6` — Long match function with per-variant text

- **Category**: Appropriate complexity
- **Pattern**: Long match function with per-variant text
- **Location**: crates/overlord/src/guard/session.rs: reason (l.268-373)
- **Evidence**: 106 lines, ~29 branches; a match on Rule where each arm both sets the mutable `guard` label and returns a paragraph; label set separately from message in ~12 arms.
- **Verification**: reason at crates/overlord/src/guard/session.rs:268-373 starts with `let mut guard = "merge guard"` (:269) and reassigns it in about 14 arms (:277-355). Arms such as GitPushProtected and OrchestratorPush inherit the default implicitly, so the label and the text are coupled only by convention. The function is mostly text, so this is low rather than medium. A rule_guard(rule)->&str table plus a text fn produces identical output.
- **Impact**: Adding a rule requires editing label and text in same arm; label default 'merge guard' is implicit for arms that forget to set it.
- **Refactor direction**: Split into rule_guard(rule)->&str and rule_text(hit, standing)->String; or a table returning (label,text).
- **Severity & priority**: Low · priority 35 · confidence 0.8
- **Status**: fixed

### `r3-dead-orch-6` — Exported constants with no production reader (kept only for a consistency test)

- **Category**: Dead code
- **Pattern**: Exported constants with no production reader (kept only for a consistency test)
- **Location**: crates/overlord/src/merge/slots/rows.rs MERGED_KINDS_SQL (l.422-423), event_kind::SETTLED_KINDS (l.408-410)
- **Evidence**: `rg -n -w MERGED_KINDS_SQL crates` finds only the definition and merge/slots/queries.rs:299/304/307, which are all inside `#[cfg(test)] mod tests`. Its doc says it exists 'as a constant, for format!', but every production query splices the `merged_kinds_sql!()` macro instead. `rg -n -w SETTLED_KINDS crates` likewise finds only the definition, doc links and queries.rs:305 (test). Its siblings are live: MERGED_KINDS is read at watcher/calibration.rs:248 and SETTLED_KINDS_SQL at merge/link_notice.rs:408.
- **Verification**: MERGED_KINDS_SQL (merge/slots/rows.rs:423) and event_kind::SETTLED_KINDS (rows.rs:410) are read only by the #[cfg(test)] consistency test in queries.rs:297-308, plus doc links. Production splices merged_kinds_sql!() (queries.rs:96/232) and reads SETTLED_KINDS_SQL and MERGED_KINDS. Deleting the two constants and rewriting the test to compare the macro and SETTLED_KINDS_SQL's literal keeps production unchanged and the agreement check intact. The SETTLED_KINDS_SQL doc at rows.rs:424 links SETTLED_KINDS and would need rewording.
- **Impact**: The merged and settled kind lists are each spelled out three times (macro or string, constant, array), two of them only for a test that checks they agree. Adding a merged kind means editing copies that production never reads.
- **Refactor direction**: Delete MERGED_KINDS_SQL and SETTLED_KINDS, and keep the macro, SETTLED_KINDS_SQL and MERGED_KINDS. Rewrite the queries.rs test to compare `merged_kinds_sql!()` with `kinds_sql(&event_kind::MERGED_KINDS)` and to pin SETTLED_KINDS_SQL's literal. Behaviour is unchanged.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `r3-design-api-6` — Unnecessary indirection (KISS): one-line wrapper that also shadows two unrelated session_of functions

- **Category**: Design principle adherence
- **Pattern**: Unnecessary indirection (KISS): one-line wrapper that also shadows two unrelated session_of functions
- **Location**: crates/overlord/src/api/routes/commands.rs:49-52 session_of
- **Evidence**: `fn session_of(call, name, project) -> Result<String, ApiError> { rpc_session(&call.deps, name, project) }` adds nothing over api::actions::rpc_session, which files.rs:228,273, reads.rs:251 and actions.rs (5 calls) call directly. The same name means different things in api/session_auth.rs:89 (web cookie session) and api/routes/mcp.rs:104 (token principal's session).
- **Verification**: api/routes/commands.rs:50-52 wraps rpc_session in a one-line forwarder used by 9 callers (326, 412, 456, 493, 561, 585, 613, 657, 713). The name collides with session_auth.rs:89 session_of (web cookie session) and routes/mcp.rs:104 session_of (token principal). The wrapper adds no behaviour; inlining it, or renaming the other functions, is a pure readability gain.
- **Impact**: Readers must check which `session_of` is in scope; the wrapper hides that commands.rs uses the same lookup as every other route.
- **Refactor direction**: Inline `rpc_session(&call.deps, ..)` at the 9 call sites in commands.rs and delete the wrapper.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `r3-design-orch-5` — Duplicated logic (DRY): slot and train display names re-derived on train Member

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): slot and train display names re-derived on train Member
- **Location**: crates/overlord/src/merge/train/rows.rs Member::label/name/train_name (L29-48) vs merge/slots/rows.rs Slot::label/name (L164-177) and merge/train/rows.rs Train::name (L353-359)
- **Evidence**: Member::label is `format!("#{}", self.slot_no)`, the same as Slot::label. Member::name is the same match as Slot::name (`{repo}#{pr}` / `{repo} (ordered)`). Member::train_name is the same match as Train::name (`{repo}#{pr}` / `{repo} (assembling)`). Each pair has the same doc text.
- **Verification**: Member::label/name/train_name (merge/train/rows.rs:31-48) reproduce Slot::label/name (merge/slots/rows.rs:165-177) and Train::name (train/rows.rs:353-359) word for word, including the '(ordered)' and '(assembling)' strings and the doc text. Free formatter functions called by all three types keep the output identical.
- **Impact**: The user-visible naming of a slot or train is defined twice. If the wording changes (e.g. '(ordered)'), the train notices and the slot notices can drift apart.
- **Refactor direction**: Add free functions `slot_name(repo, pr)` and `train_name(repo, train_pr)` in their row modules. Have Slot::name, Train::name and the Member methods all call them, and Member::label call the shared `#{slot_no}` formatter.
- **Severity & priority**: Low · priority 35 · confidence 0.95
- **Status**: fixed

### `r3-design-orch-6` — Duplicated logic (DRY): main-session name lookup written as raw SQL in swarm/restart.rs beside store::sessions::main_session

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): main-session name lookup written as raw SQL in swarm/restart.rs beside store::sessions::main_session
- **Location**: crates/overlord/src/swarm/restart.rs fn recorded_main (L28-37, used L45, L117); crates/overlord/src/store/sessions.rs main_session/main_name (L427-447) and the inline copy at L711-716
- **Evidence**: restart.rs runs its own `SELECT name FROM sessions WHERE workspace=? AND main=1 ... .optional()`. store/sessions.rs answers the same question with main_session (the same SQL with `{COLUMNS}`, refusing when absent) and main_name, and repeats the name-only query again inline at L711-716. That makes three spellings of the main-session predicate, one of them outside the store module that owns the sessions table.
- **Verification**: swarm/restart.rs:28-37 recorded_main runs its own `SELECT name FROM sessions WHERE workspace=? AND main=1 .optional()`. store/sessions.rs:427-442 main_session runs the same predicate, and write_main repeats the name query inline at sessions.rs:711-716. A store::sessions function returning Option<String>, used by all three, preserves behaviour; main_session keeps its assert_workspace and its refusal text.
- **Impact**: How a workspace's main session is found lives in two modules. If that rule changes (for example, to exclude gone rows), swarm/restart.rs keeps the old query, and the compiler gives no warning.
- **Refactor direction**: Add `store::sessions::main_name_opt(db, key) -> Result<Option<String>, Error>` that holds the single query. Make main_name/main_session build on it, and have swarm/restart.rs recorded_main and the inline query at sessions.rs:711 call it.
- **Severity & priority**: Low · priority 35 · confidence 0.9
- **Status**: fixed

### `r3-arch-api-6` — Leaky abstraction: sessions table queried by raw SQL outside store::sessions

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: sessions table queried by raw SQL outside store::sessions
- **Location**: crates/overlord/src/session_host.rs: RpcHost::is_main (l.361-376), RpcHost::new db field (l.242)
- **Evidence**: RpcHost, the adapter over the session host's rpc Backend, holds an Arc<Mutex<Db>> only to run "SELECT 1 AS one FROM sessions WHERE main=1 AND pane=?1 LIMIT 1". store/sessions.rs owns the sessions table (main_session l.427, pane lookups l.242) and has no by-pane main check, so the main-session rule lives in the host adapter.
- **Verification**: RpcHost::is_main (session_host.rs:361-376) runs 'SELECT 1 AS one FROM sessions WHERE main=1 AND pane=?1 LIMIT 1' on the db it holds (session_host.rs:242). store/sessions.rs has main_session(:427) and node_of_pane(:238) but no by-pane main check. Adding store::sessions::is_main_pane with the same query and calling it from is_main is behaviour-preserving, and both files are free.
- **Impact**: A change to how the main session is recorded (columns, the sessions_main index semantics) must also find this adapter; the process-host seam gets a db dependency it otherwise does not need.
- **Refactor direction**: Add store::sessions::is_main_pane(db, pane) and call it from RpcHost::is_main (or from the swarm callers reassign.rs:48/set_model.rs:372), dropping the raw SQL.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r3-arch-rustlib-3` — Misplaced module: a shared-core module whose only consumer is one frozen migration step, with a stale ownership doc

- **Category**: Architecture coherence
- **Pattern**: Misplaced module: a shared-core module whose only consumer is one frozen migration step, with a stale ownership doc
- **Location**: crates/overlord-core/src/citation.rs (whole module, l.1-2 doc; MESSAGE_SOURCES l.5, citation l.14, sent_ts l.24, provenance l.46); sole consumer crates/overlord-db/src/migrations.rs:3170 (step 9)
- **Evidence**: Doc says it is 'Shared by the todo store, which records both when a todo is written, and the db migration'. rg finds no use of overlord_core::citation anywhere but migrations.rs, and no Rust writer of todos remains (no INSERT/UPDATE todos outside migrations). The channel list is re-spelled separately in overlord/src/api/routes/sources.rs:31 and cli/tree.rs:70-127.
- **Verification**: rg finds overlord_core::citation used only at migrations.rs:3170 (step 9), while citation.rs:1-2 says the todo store also uses it. The doc is stale and the pub module is misplaced in the shared core crate. Correcting the doc is trivially safe. Moving the module into overlord-db changes only an import path in step 9 and nothing it writes.
- **Impact**: The shared core crate carries 110 LOC of pub API that only a frozen step uses; the doc misleads readers into thinking the live todo path depends on it, and any 'cleanup' of it changes a shipped migration.
- **Refactor direction**: Move citation.rs into overlord-db as a private frozen helper of step 9 (or the frozen submodule above), and fix the doc; no behaviour change.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r3-arch-web-3` — Shared page scaffolding owned by a feature

- **Category**: Architecture coherence
- **Pattern**: Shared page scaffolding owned by a feature
- **Location**: web/src/features/workspace/Page.tsx: WorkspacePage (24-98); importers: brief/Brief.tsx:12, chat/OwnerAsks.tsx:9, chat/Stopped.tsx:11, home/NeedsYou.tsx:14, inbox/InboxPage.tsx:26, memory/MemoryPage.tsx:40, notify/Centre.tsx:12, processes/ProcessesPage.tsx:20, roles/RolesPage.tsx:11, schedules/SchedulesPage.tsx:9, sessions/TicketsPage.tsx:19
- **Evidence**: WorkspacePage provides the panel context `Ctx` (act, answer, hrefOf, open, prompt, vocab) that components/panel/{Section,SessionLink,actions} consume, plus the prompt and ask dialogs; 11 features in 11 files import it. The consumers of that context and the rest of the page chrome live in components/panel and components/page, while the provider sits in features/workspace, which itself imports features/asks/AskDialog.
- **Verification**: WorkspacePage from features/workspace/Page.tsx is imported by 11 production files across 11 features (brief/Brief.tsx:12, inbox/InboxPage.tsx:26, sessions/TicketsPage.tsx:19, and others). It also imports features/asks/AskDialog, so it acts as a shared layer hidden under features/. Moving it means injecting AskDialog to avoid a components->features edge, which is a mechanical, behaviour-preserving move. Not a behaviour bug.
- **Impact**: Every list page depends on a sibling feature for its basic frame, so features/workspace is a de-facto shared layer hidden under features/; the panel context's provider and consumers live in different layers, which a reader must discover by search. Same kind as round 2's r2-arch-web-7 (Callout moved to components/panel).
- **Refactor direction**: Move WorkspacePage (and PromptDialog it owns) next to its context's consumers, e.g. components/panel/PanelPage.tsx, injecting the ask dialog as it does now; leave features/workspace with its real feature content (Alerts, Asks) or fold those where they are used.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: fixed

### `r3-clarity-api-4` — Magic numbers: seconds-to-milliseconds and seconds-per-day factors inlined at each call

- **Category**: Code clarity
- **Pattern**: Magic numbers: seconds-to-milliseconds and seconds-per-day factors inlined at each call
- **Location**: crates/overlord/src/api/routes/panel.rs:279,1596,1645; api/routes/reads.rs:498,540; api/routes/accounts.rs:56; api/routes/files.rs:275; api/topics.rs:256; cli/jobs.rs:65; guard/host.rs:259; api/files.rs:455; 86_400.0 at api/auth/audit.rs:30, api/routes/plugin_v1.rs:549
- **Evidence**: `now * 1000.0` / `call.now() * 1000.0` converts the f64-seconds clock to milliseconds in 10+ places of the slice, with no named helper. `86_400.0` (one day) is inlined at audit.rs:30 and plugin_v1.rs:549, while merge/post_merge.rs and tests each declare their own DAY constants.
- **Verification**: The bare `* 1000.0` seconds-to-ms factor is inlined in free files: api/topics.rs:256, api/routes/accounts.rs:56, files.rs:275, panel.rs:279/1596/1645, reads.rs:498/540, cli/jobs.rs:65, guard/host.rs:259. 86_400.0 is inlined at api/auth/audit.rs:30 and api/routes/plugin_v1.rs:549, while merge/post_merge.rs:36 has its own constant. A now_ms() helper and a DAY_SECONDS const are a mechanical, behaviour-preserving fix as long as the off-limits sites (cli/guard.rs, merge/post_merge.rs) are left alone.
- **Impact**: The unit of each `at`/`now` value is implicit. Whether a value is seconds or ms shows only at the multiplication, so a missed or doubled factor gives a timestamp off by 1000x and nothing flags it.
- **Refactor direction**: Add one `ms(seconds: f64) -> f64` (or `now_ms()` on ApiDeps/Call) and a shared `DAY_SECONDS` const, then replace the inlined factors.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: partly fixed: cli/jobs.rs, guard/host.rs (R3FixSupervisor) and merge/post_merge.rs (off-limits, ci-own-runners) left to their owners

### `r3-clarity-daemon-7` — Misleading name: query-sounding `due` claims rows, returning an anonymous (String, String)

- **Category**: Code clarity
- **Pattern**: Misleading name: query-sounding `due` claims rows, returning an anonymous (String, String)
- **Location**: crates/overlord/src/watcher/store.rs: due (209-249); caller watcher/loop_.rs:112-115
- **Evidence**: `due(db, now, limit)` UPDATEs each row's next_run_ts by CLAIM_SECONDS (240-243) so no second pass takes it, and returns Vec<(String, String)> that the caller destructures as (key, slug). The name reads as a pure read; the side effect is visible only in the doc comment.
- **Verification**: watcher/store.rs:209 `due` runs an UPDATE that pushes next_run_ts ahead by CLAIM_SECONDS (store.rs:240-243) and returns an anonymous Vec<(String, String)> of (workspace, slug). The query-sounding name hides that side effect. Renaming it to claim_due with a named return type is behaviour-preserving, and watcher/ is not held.
- **Impact**: A caller using due() to preview or count due watchers would claim them and delay their runs by CLAIM_SECONDS.
- **Refactor direction**: Rename to claim_due and return a small struct { workspace, slug } (or a named type alias) instead of the tuple.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r3-clarity-web-4` — Magic numbers: the cite frame's edge margin repeated as a bare 16/8

- **Category**: Code clarity
- **Pattern**: Magic numbers: the cite frame's edge margin repeated as a bare 16/8
- **Location**: web/src/components/cite/geometry.ts:12 (clamp); web/src/features/artifacts/ArtifactCite.tsx:64, 89; web/src/features/chat/CiteSelection.tsx:130, 155
- **Evidence**: geometry.ts names FIELD_WIDTH and FIELD_ROOM but clamp uses `Math.min(size, width - 16) / 2 + 8`; ArtifactCite repeats `FIELD_WIDTH + 16` and `Math.min(FIELD_WIDTH, width - 16)`, CiteSelection repeats `Math.min(FIELD_WIDTH, writing.width - 16)`; CiteSelection:155 `picked.room >= 44` decides above/below with another unnamed px value.
- **Verification**: geometry.ts:12 uses width-16 and +8; ArtifactCite.tsx:64,89 and CiteSelection.tsx:130 repeat 16; CiteSelection.tsx:155 uses unnamed 44. Naming constants is behaviour-preserving.
- **Impact**: The 8px side margin (16 total) is one layout rule spread as five literals over three files; changing it in clamp alone misaligns the field's width with its clamped position.
- **Refactor direction**: Export `FRAME_MARGIN = 8` (and a named button-room constant for 44) from geometry.ts, or a `fieldWidth(width)` helper, and use them in both callers.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r3-clarity-web-5` — Magic numbers: scroll thresholds in the ticket history repeated unnamed

- **Category**: Code clarity
- **Pattern**: Magic numbers: scroll thresholds in the ticket history repeated unnamed
- **Location**: web/src/features/sessions/TicketHistory.tsx:586 (layout effect), :615 and :618 (onScroll)
- **Evidence**: `el.scrollTop > 8` (586) and `el.scrollTop <= 8` (615) are the same 'reader is at the top' tolerance written twice; `el.scrollHeight - el.scrollTop - el.clientHeight < 240` (618) is the load-older distance. Elsewhere the slice names such values (STICK_THRESHOLD in useStickToBottom.ts, SNAP_PX/CLICK_PX in UsageForecast.tsx).
- **Verification**: TicketHistory.tsx:586 and :615 both use 8, :618 uses 240, unnamed. Extracting constants changes nothing.
- **Impact**: The pill reset and the keep-position logic must agree on 8; nothing ties the two literals, and 240's meaning must be inferred.
- **Refactor direction**: Name `AT_TOP_PX = 8` and `LOAD_OLDER_PX = 240` at the top of TicketHistory.tsx and use them at the three sites.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r3-clarity-web-7` — File name does not match its export

- **Category**: Code clarity
- **Pattern**: File name does not match its export
- **Location**: web/src/features/chat/TaskText.tsx:9 (export TaskChip)
- **Evidence**: TaskText.tsx's only export is `TaskChip`; no `TaskText` symbol exists, while the sibling TaskLink.tsx exports TaskLink/TaskLabel.
- **Verification**: TaskText.tsx's only export is TaskChip (line 9), imported by Chip.tsx:23 and TicketCard.tsx:33. Rename file to TaskChip.tsx and update two imports; safe.
- **Impact**: Searching for TaskChip's file by name fails; the module name suggests a text formatter.
- **Refactor direction**: lsp rename_file TaskText.tsx -> TaskChip.tsx.
- **Severity & priority**: Low · priority 30 · confidence 0.95
- **Status**: fixed

### `r3-complex-api-3` — High parameter count (data clump)

- **Category**: Appropriate complexity
- **Pattern**: High parameter count (data clump)
- **Location**: crates/overlord/src/rpc/supervisor/child.rs: wire (l.410) and its call in launch (l.386); isolation/spawner.rs: spawn (l.186)
- **Evidence**: wire takes 11 params (needs #[allow(clippy::too_many_arguments)]); session/entry_id/child_id/pid always travel together; spawner::spawn takes 10 params (conn, live, allowed, setpriv, user, argv, env, cwd, group, fds) also lint-suppressed or near it; cli/mod.rs run_leaf has 11 and prepare 7.
- **Verification**: wire at child.rs:409-423 takes 11 parameters under #[allow(clippy::too_many_arguments)], and isolation/spawner.rs:185-197 spawn takes 10, receiving the fields of Request::Spawn destructured at spawner.rs:151. Both allows carry a stated reason or are local, and the u64 ids sit next to each other, so a positional mix-up is plausible but not observed. This is low friction. Passing the Request::Spawn fields as one struct, and grouping ChildIds/ChildIo, is behaviour-preserving.
- **Impact**: Positional-arg mix-ups of same-typed values (u64 ids, strings); every new piece of child state widens the signature.
- **Refactor direction**: Introduce ChildIds{session,entry_id,child_id,pid}, ChildIo{stdin,queued,stdout,stderr,ring} and a SpawnRequest struct (already exists as Request::Spawn in the client) reused by the spawner.
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: partly fixed: isolation/spawner.rs `spawn` (10 params) not changed

### `r3-complex-api-10` — Branch chain used as data table

- **Category**: Appropriate complexity
- **Pattern**: Branch chain used as data table
- **Location**: crates/overlord/src/api/routes/panel.rs: char_cells (l.78-141)
- **Evidence**: 64 lines with a ~16-term `||` chain of range checks for zero-width plus a second chain for wide characters (cc ~58), a hand-copied Unicode width table.
- **Verification**: panel.rs:78-141 char_cells is two long || chains of contains() checks, one for zero-width (~17 terms) and one for wide ranges (~40 terms). The doc comment (l.76-77) states it mirrors Bun's stringWidth, so swapping in unicode-width would change outputs and is not behaviour-preserving. Moving the same ranges into two static sorted (lo,hi) slices with a binary search or any() keeps the results identical.
- **Impact**: Unreadable and unverifiable against Unicode data; high apparent complexity for pure data.
- **Refactor direction**: Replace with static sorted range slices and binary_search (or use unicode-width), two tables of (lo,hi).
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r3-complex-web-2` — Long component with dense conditional styling and event logic

- **Category**: Appropriate complexity
- **Pattern**: Long component with dense conditional styling and event logic
- **Location**: web/src/features/table/rows.tsx:147-303 BodyRow
- **Evidence**: ~156 lines, ~27 decision points (&&, ?., ternaries); one cn() call with 8 conditional class branches (link/attention/selected/current/flash), plus inline onClick with nested portal-bubbling check, and the 'quiet' cell filter chaining filter/map/filter
- **Verification**: BodyRow at web/src/features/table/rows.tsx:147-303 exists with the quiet/second filter-map-filter chain and a cn() call with many conditional branches. Conditional cn() classes are idiomatic and already backed by ATTENTION/FLASH tables (rows.tsx:101,111), so the measurable cost is modest; extracting rowClassName and secondLineCells as pure functions is a safe, behaviour-preserving refactor. Downgraded to low.
- **Impact**: Row look rules, click routing and second-line cell selection mixed in one function; any visual-state change touches the same expression
- **Refactor direction**: Extract rowClassName(state) pure function, secondLineCells(row, aside, primary) and an onRowClick handler
- **Severity & priority**: Low · priority 30 · confidence 0.7
- **Status**: fixed

### `r3-complex-web-11` — Very long file of rule-editing components

- **Category**: Appropriate complexity
- **Pattern**: Very long file of rule-editing components
- **Location**: web/src/features/settings/roles/PartEditor.tsx (867 lines): RuleRow 465-591 (126), BlockField 200-313 (113), RuleFields 313-418 (105), RuleEditor 591-683 (92)
- **Evidence**: Four functions each >90 lines in one 867-line file; setExample/add closures rebuild the draft with spread+map
- **Verification**: PartEditor.tsx is 867 lines with BlockField (:200), RuleFields (:313), RuleRow (:465) and RuleEditor (:591) each about 90-126 lines. Its draft updaters rebuild the draft with spread+map inline (:332-335, :342, :356, :392, :624). All of it serves one feature (editing a role part), so the 'mixes unrelated concerns' medium criterion is not met and no cyclomatic complexity above 15 was shown; this is low. Splitting the file per component and moving the draft updaters into a pure module preserves behaviour.
- **Impact**: File mixes block, rule and example editors; changes to one edit a huge file
- **Refactor direction**: Split into BlockField.tsx, RuleFields.tsx, RuleRow.tsx and put draft updaters (withExample, withAdded) in a pure module
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: fixed

### `r3-dead-api-1` — Unreferenced method (no caller anywhere)

- **Category**: Dead code
- **Pattern**: Unreferenced method (no caller anywhere)
- **Location**: crates/overlord/src/isolation/client.rs SpawnerClient::socket (l.70-72)
- **Evidence**: rg '\.socket\(\)' over crates/ (tests included) finds no call. Its only in-file uses are field reads `self.socket` in connect() (l.75,78). The method is ungated `pub`, so rustc's dead_code lint does not see it because lib.rs exports `pub mod isolation`.
- **Verification**: SpawnerClient::socket at isolation/client.rs:70 is a pub accessor. Grepping crates/ for `.socket()` finds no call; connect() reads the private field directly. Deleting it changes no output.
- **Impact**: It adds a public accessor for the spawner socket path that nothing reads. A reader may assume some other component locates the spawner through the client.
- **Refactor direction**: Delete `SpawnerClient::socket`. connect() keeps reading the private field.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r3-dead-api-2` — Unreferenced export (test-only function left ungated)

- **Category**: Dead code
- **Pattern**: Unreferenced export (test-only function left ungated)
- **Location**: crates/overlord/src/api/dismissals.rs write_dismissed (l.38-42)
- **Evidence**: Production code writes dismissals only through dismiss() (routes/panel.rs:30) and forget_cleared() (routes/reads.rs:91), and both call the private replace(). rg -w write_dismissed over crates/ finds only the definition and src/tests/api_panel.rs:900,939.
- **Verification**: write_dismissed (api/dismissals.rs:39) is referenced only by src/tests/api_panel.rs:900,939. Production writers are dismiss() and replace(). Gating it #[cfg(test)] is safe. Tests under src/tests are in the same crate, so they keep compiling.
- **Impact**: A third public writer, used by no production code, ships next to the two real ones. The module doc names only dismiss and forget_cleared as writers, so the extra entry point misleads anyone looking for how the file gets rewritten.
- **Refactor direction**: Gate write_dismissed with #[cfg(test)], or change the api_panel test to seed the file with dismiss() and delete write_dismissed.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r3-dead-daemon-1` — Unreferenced export

- **Category**: Dead code and unused artifacts
- **Pattern**: Unreferenced export
- **Location**: crates/overlord/src/mimic/config.rs:25-26 SETUP_DEFAULT_URL
- **Evidence**: `pub const SETUP_DEFAULT_URL: &str = "http://localhost:8787";` documented as 'What the setup form offers first'. `rg -w SETUP_DEFAULT_URL crates web/src packages` finds only the definition: no Rust caller, no test, and the API's setup payload (api/setup.rs:79-81 `mimic_url: Option<String>`) carries no default. The web setup form (web/src/features/setup/*.tsx) offers no default URL either.
- **Verification**: mimic/config.rs:26 defines SETUP_DEFAULT_URL. rg across crates, web/src and packages finds only that definition. The setup form's default comes from packages/core/src/setup/model.ts:6 (MIMIC_DEFAULT_URL), so the doc 'What the setup form offers first' describes nothing the Rust side does. Deleting the constant changes no output.
- **Impact**: The constant and its doc describe a behaviour the setup form no longer has, so a reader looking for the default Mimic address finds a value nothing applies.
- **Refactor direction**: Delete the constant and its doc line. If the setup form should offer a default again, wire it through api/setup.rs instead.
- **Severity & priority**: Low · priority 30 · confidence 0.95
- **Status**: fixed

### `r3-dead-daemon-3` — Production function used only by tests

- **Category**: Dead code and unused artifacts
- **Pattern**: Production function used only by tests
- **Location**: crates/overlord/src/mimic/models_yml.rs:128-129 read_listed
- **Evidence**: `pub fn read_listed(env: &Env) -> Option<Vec<ModelInfo>>` has no production caller: `rg -w read_listed crates` finds only tests/mimic_models_yml.rs:66, tests/mimic_sync.rs:14 and tests/mimic_upgrade.rs:47. It is not `#[cfg(test)]`, unlike the slice's other test-only readers (date_parse.rs cursor_of/utc_day/utc_iso, secrets/mod.rs require_secret, lavish/runtime.rs handoff_keys, mesh_bridge.rs proxy_of).
- **Verification**: models_yml.rs:129 read_listed is pub and not cfg(test), and rg -w read_listed finds callers only under src/tests (mimic_models_yml, mimic_sync, mimic_upgrade). Those are cfg(test) modules in the same crate, so gating the function #[cfg(test)] keeps them compiling and changes nothing in production.
- **Impact**: The release binary ships a YAML reader nothing runs, and its pub status suggests the daemon reads models.yml back, which it does not.
- **Refactor direction**: Gate it `#[cfg(test)]`, following the slice's convention for test oracles, or move it into the tests' shared helper.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r3-design-daemon-3` — Duplicated logic (DRY): inline poison-tolerant locking still bypasses crate::locks::lock (r2-design-daemon-1 remainder)

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): inline poison-tolerant locking still bypasses crate::locks::lock (r2-design-daemon-1 remainder)
- **Location**: crates/overlord/src/sweeper/broadcast.rs:135,180; crates/overlord/src/omp.rs:230,237; crates/overlord/src/config/daemon.rs:207; crates/overlord/src/vigie/outbox.rs:382-384 OutboxLoop::lock
- **Evidence**: These free files still write `.lock().unwrap_or_else(PoisonError::into_inner)` inline (sweeper/broadcast.rs twice, using the fully qualified std::sync::PoisonError, omp.rs twice, config/daemon.rs once) instead of calling locks::lock, which is defined at locks.rs:6. vigie/outbox.rs keeps a private `fn lock(&self)` method that only forwards to locks::lock.
- **Verification**: sweeper/broadcast.rs:135,180 use db.lock().unwrap_or_else(std::sync::PoisonError::into_inner); omp.rs:230,237 do the same on READY; vigie/outbox.rs:382-384 OutboxLoop::lock only forwards to locks::lock (locks.rs:6). Pure behaviour-identical replacement. config/daemon.rs:207 is held (sec-node-hardening) and must be skipped.
- **Impact**: The poison policy is still stated in several places in the daemon slice, which is the drift that round 2 partly fixed.
- **Refactor direction**: Replace the inline uses with crate::locks::lock(&m), and inline the vigie/outbox.rs forwarder as lock(&self.db).
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: partly fixed: config/daemon.rs:207 is off-limits, deferred: sec-node-hardening

### `r3-design-rustlib-8` — Speculative generality (YAGNI): one-variant table enum wrapped by a second enum (r2-design-rustlib-5; its blocker api/routes/panel.rs is now free)

- **Category**: Design principle adherence
- **Pattern**: Speculative generality (YAGNI): one-variant table enum wrapped by a second enum (r2-design-rustlib-5; its blocker api/routes/panel.rs is now free)
- **Location**: crates/overlord-db/src/ids.rs::IdTable (l.43), NearTable (l.57), find_id/require_id
- **Evidence**: `pub enum IdTable` (l.43) still has the single variant Pins, and NearTable (l.57) wraps it as NearTable::Id(IdTable) only to add Subjects; round 2 found every require_id caller passing IdTable::Pins with the noun "pin" (cli/verbs.rs, api/routes/panel.rs).
- **Verification**: crates/overlord-db/src/ids.rs:43 IdTable has only the Pins variant and NearTable (ids.rs:57-60) wraps it as Id(IdTable); every require_id caller passes IdTable::Pins with noun "pin" (cli/verbs.rs:299,331,352; api/routes/panel.rs:188), and which_id.rs:51 uses NearTable::Id(IdTable::Pins). Flattening to NearTable{Pins,Subjects} and pin-specific find/require functions keeps the same SQL and refusal text, so it is behaviour-preserving; tests in overlord-db/src/tests/ids.rs would need call-site updates, not deletion. Not a bug, pure speculative generality.
- **Impact**: Callers pass two arguments that can take one value; readers trace an enum and a format!-built table name to learn only `pins` is queried.
- **Refactor direction**: Replace with find_pin_id/require_pin_id carrying `pins` and "pin" inside, and flatten NearTable to {Pins, Subjects}; reintroduce a table enum when a second id table appears.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r3-design-web-5` — Duplicated logic (DRY): coarse-pointer hit-area class string copied per file

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): coarse-pointer hit-area class string copied per file
- **Location**: web/src/features/memory/MemoryPage.tsx:45-46 (TAP), features/settings/Row.tsx:75, features/sessions/AskChip.tsx:21, features/processes/ProcessesPage.tsx:78, features/sessions/TicketPanel.tsx:94
- **Evidence**: Each file carries the same `relative … pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:top-1/2 pointer-coarse:after:h-11 pointer-coarse:after:min-w-11 pointer-coarse:after:-translate-y-1/2` expanded-touch-target recipe as a string literal (a 200-char constant in MemoryPage). Also `BUSY` is declared as a module constant in AskDialog.tsx:34 and MemoryPage.tsx:49 with different values.
- **Verification**: Only MemoryPage.tsx:46 and settings/Row.tsx:75 hold the same pointer-coarse:after recipe including min-w-11. ProcessesPage.tsx:78 and TicketPanel.tsx:94 omit min-w-11, AskChip.tsx:21 uses -inset-y-2.5, and inbox/pickers.tsx:114 is a centred variant, so these are similar but not identical copies. The two BUSY constants (AskDialog.tsx:34, MemoryPage.tsx:49) are module-local with different meanings, so that part is only a naming issue. A shared utility for the common part keeps the existing variants as additions.
- **Impact**: The 44px touch target rule is encoded five times; changing it (or fixing one copy) leaves the others, and the same constant name BUSY means two things.
- **Refactor direction**: Put the recipe in one tailwind utility/@utility in the CSS or one exported constant in components/, and name the two BUSY constants for what they are.
- **Severity & priority**: Low · priority 30 · confidence 0.7
- **Status**: partly fixed: shared recipe done; AskChip (-inset-y-2.5) and pickers.tsx (centred) are different recipes and stay

### `r3-design-web-6` — Duplicated logic (DRY): repeated settings list-row class

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): repeated settings list-row class
- **Location**: web/src/features/settings/MarketplacesPane.tsx:36, settings/McpServers.tsx:227, settings/VaultPane.tsx:74 and :163
- **Evidence**: The same `<li className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3.5 text-sm">` row appears 4 times.
- **Verification**: The exact <li className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3.5 text-sm"> appears at MarketplacesPane.tsx:36, McpServers.tsx:227 and VaultPane.tsx:74/163. A shared class constant or row component is trivial and does not change output.
- **Impact**: Row spacing for the settings lists is changed in four places.
- **Refactor direction**: A shared SettingsListRow (or class constant) in features/settings.
- **Severity & priority**: Low · priority 30 · confidence 0.95
- **Status**: fixed

### `r3-design-web-7` — Duplicated logic (DRY): save-blob-as-file helper written twice

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): save-blob-as-file helper written twice
- **Location**: web/src/components/ImageViewer.tsx: download (l.84-93) and web/src/features/theme/ThemeSection.tsx: download (l.64-71)
- **Evidence**: Both create an <a>, set href to an object URL and `download`, call click(). ThemeSection revokes the URL immediately after click; ImageViewer's blobUrl revokes after a 60 s timer (l.76). Two functions named `download` with different revoke timing.
- **Verification**: ThemeSection.tsx:64-71 calls URL.revokeObjectURL right after link.click(), while ImageViewer.tsx:76 revokes after 60 s. Revoking synchronously can drop the download in some browsers, a minor BUG risk in the theme export. A shared saveBlob(blob, name) using the delayed revoke keeps the file name and contents unchanged; ImageViewer's fetch step stays separate.
- **Impact**: The revoke-too-early risk (Safari/Firefox can drop a download whose URL is revoked synchronously) lives in one copy only.
- **Refactor direction**: One `saveBlob(blob, name)` in lib/ with a single revoke policy used by both.
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: ticket: quality-r3-minor-bugs (the shared helper would change when ThemeSection revokes its URL)

### `r3-state-api-3` — Per-session in-memory cache never pruned

- **Category**: State management
- **Pattern**: Per-session in-memory cache never pruned
- **Location**: crates/overlord/src/api/routes/reads.rs: ReadsSeams.conversations (l.41), conversation_id (l.193-225)
- **Evidence**: conversation_id inserts session -> Conversation{file, id} on every miss (reads.rs:216-224) and only replaces an entry when the same session's file changes. No path removes an entry when a session ends: rg finds `conversations` only at l.41 and l.203. The map lives as long as the ApiDeps.
- **Verification**: conversation_id inserts session -> Conversation on every cache miss (reads.rs:220-229), and nothing removes entries. The not-running refusal path (reads.rs:194-202) returns early without pruning. Growth is bounded only by the number of distinct sessions read over the daemon's life, so impact is minor. Removing the entry on the refusal path changes only cache hits, never outputs or error text, so the fix is behaviour-preserving.
- **Impact**: overlordd's memory grows with every session ever read through GET /sessions/{id}/last-request during its life. An ended session's entry stays until restart. Each entry is small, but the growth has no bound.
- **Refactor direction**: Drop the entry when the session's child is no longer running: conversation_id already learns this from rpc.status and can remove `session` on its refusal path. Alternatively, keep the cache with the session host's per-session state so it ends with the session.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r3-state-daemon-1` — Singleton with mutable state / hidden side effect (re-report of round-1 state-daemon-1, now free)

- **Category**: State management
- **Pattern**: Singleton with mutable state / hidden side effect (re-report of round-1 state-daemon-1, now free)
- **Location**: crates/overlord/src/config/settings.rs :: static SLOTS, register_slot, slot, slots (l.82-107); writer crates/overlord/src/cli/mod.rs :: registry (l.855-860); readers settings.rs l.633, l.712
- **Evidence**: `static SLOTS: RwLock<BTreeMap<Slot, Arc<dyn SlotSource>>>` is a process-wide registry. Its only production writer is `cli::registry(env)` (cli/mod.rs:857), a function named and typed as a builder (`-> Result<Registry, Error>`) that also fills `Slot::Schedules` with `CronSettings`. The settings rows and writes (`slots()` at settings.rs:633 and :712, `slot_rows`) depend on whether that call already happened in the process. Three test modules re-register the slot by hand: tests/api_settings.rs:109, tests/config_settings.rs:1222, tests/vigie_settings.rs:39. The `Slot` enum now has one variant (`Schedules`, l.49-53), yet the module doc (l.9-10) still says 'Three are filled ... Schedules (11) and Scout (14)'.
- **Verification**: Static SLOTS (settings.rs:82) is filled only by cli::registry (cli/mod.rs:857) and the module doc (l.9-10) is stale (one Slot variant). However the root file config/settings.rs is held by server-chrome-live-view, so only deferred; behaviour impact is minor, so downgrade to low.
- **Impact**: The settings page's Schedules rows and their writer depend on hidden initialization order. An entry point that builds the settings API without calling `cli::registry` loses those rows, and nothing fails. Tests cannot use another source without racing other tests that write the same global.
- **Refactor direction**: Build the slot map once at the composition root, where `cli::registry` and the daemon compose. Pass it (`Arc<BTreeMap<Slot, Arc<dyn SlotSource>>>`) in the settings deps that `settings`, `set_setting` and `unset_setting` already receive, and have tests construct their own. Then drop the static. Because only one slot is left, an `Option<Arc<dyn SlotSource>>` for Schedules is enough. Fix the stale module doc. Behaviour is unchanged.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: deferred: server-chrome-live-view

### `r3-state-orch-1` — Overly broad scope: private helpers take the whole Swarm dependency bag (db, host, models, clock, env, notify, random, tickets, pause_cron, hooks) but read only its db

- **Category**: State management
- **Pattern**: Overly broad scope: private helpers take the whole Swarm dependency bag (db, host, models, clock, env, notify, random, tickets, pause_cron, hooks) but read only its db
- **Location**: crates/overlord/src/swarm/restart.rs::recorded_main (l.28-37); crates/overlord/src/swarm/restore.rs::home_label (l.354-363), sessions_of (l.494-); crates/overlord/src/swarm/stop.rs::sessions_of (l.30-37); crates/overlord/src/swarm/snapshot.rs::watched (l.47-); crates/overlord/src/swarm/dispatch.rs::gh_line (l.59-73)
- **Evidence**: Each signature is `fn …(s: &Swarm, …)` and the body's only use of `s` is `s.db()` (e.g. recorded_main: `s.db().conn().query_row("SELECT name FROM sessions WHERE workspace=? AND main=1" …)`; stop.rs sessions_of: `let db = s.db(); sessions(&db, …).chain(standing_sessions(&db, key)?)`; gh_line: `gh_account(&s.db(), key, &repo)`). A scan of every `s: &Swarm` function in swarm/ and merge/ (outside off-limits files) found 22 whose only field access is `s.db`, of which these six neither pass `s` on nor call the host. Swarm (swarm/mod.rs:74-95) carries 10 shared handles, including the mutable `db: Arc<Mutex<Db>>` and the host that starts/stops children.
- **Verification**: All six helpers exist and use `s` only through `s.db()`: restart.rs:28-37, restore.rs:354-362 and 494-, stop.rs:30-37, snapshot.rs:47-67, dispatch.rs:59-72; swarm/fallback.rs:249 already takes `db: &Db`, so the codebase holds two conventions for the same kind of helper. Impact is comprehension/testability friction, not a runtime bug, so low is right. A behaviour-preserving fix (callers pass `&s.db()` / `&db`) touches only free files; for gh_line keep the db lock taken after the `origin_repo_of` exec call (e.g. pass the guard only at the gh_account call or keep lock scope as now) so lock hold time around the subprocess does not change.
- **Impact**: A reader cannot tell from the signature that these helpers are pure db reads: `&Swarm` grants the session host, notify and cron-pause handles, so every caller must read the body to know no child is stopped or prompted. Each helper also takes the db lock itself, so a caller that already holds a `Db` guard cannot reuse it in the same read and the helper cannot run inside a caller's transaction. Tests must build a full Swarm to exercise a SELECT.
- **Refactor direction**: Change these private helpers to take `db: &Db` (the callers already call `s.db()` nearby) and keep `&Swarm` only on functions that use the host, notify or clock. Behaviour is unchanged: each still runs the same query on the same handle, with the lock taken once by the caller.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: fixed

### `r3-state-rustlib-3` — Thread-local budget silently changes a public function's behaviour and makes its argument dead when nested (r2-state-rustlib-2, still present, now scannable)

- **Category**: State management
- **Pattern**: Thread-local budget silently changes a public function's behaviour and makes its argument dead when nested (r2-state-rustlib-2, still present, now scannable)
- **Location**: crates/overlord-core/src/guard/shell.rs thread_local BUDGET (l.249-252), parse (l.282-332), tick/clock/deeper/room (l.335-405); nested callers at l.815, 1156, 1331
- **Evidence**: parse(text, limits) first checks BUDGET.with_borrow(Option::is_some) (l.283) and, when set, ignores `limits` and only calls deeper() and read(text). BUDGET is only ever set on the spawned guard-parse thread (l.313-318), so the nested path is reachable only from Reader's own calls, each passing a never-read ParseLimits::default(). tick/clock/deeper/room all read the thread-local instead of a parameter.
- **Verification**: shell.rs:283-286: parse() returns read(text) when the BUDGET thread-local is set and never reads `limits`. BUDGET is installed only on the guard-parse thread (shell.rs:313-318). The nested callers at shell.rs:815 and 1156 pass ParseLimits::default(), which is ignored. tick/clock/deeper/room (shell.rs:335-405) read the thread-local. The cost is comprehension, not behaviour. Threading the budget through Reader explicitly preserves behaviour.
- **Impact**: A caller cannot tell from the signature whether its limits apply; a future caller passing tighter limits from inside the reader gets no effect and no error.
- **Refactor direction**: Keep parse(text, limits) as the top-level entry that builds a Budget; give Reader a `&RefCell<Budget>` field and have nested reads call a private read_nested(text, &budget), with tick/clock/deeper/room taking the budget explicitly.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: partly fixed: tick/clock/deeper/room still read the thread-local

### `r3-dead-api-3` — Unreferenced export (test-only wrapper)

- **Category**: Dead code
- **Pattern**: Unreferenced export (test-only wrapper)
- **Location**: crates/overlord/src/api/events.rs encode_event_id (l.69-72)
- **Evidence**: Production code frames ids through the private agent_id() (l.75). rg -w encode_event_id over crates/ finds only the definition, two doc links (l.74, l.83) and src/tests/api_events.rs:22,1245,1248. The function is ungated pub.
- **Verification**: encode_event_id (api/events.rs:70) is used only in src/tests/api_events.rs:22,1245,1248. Production calls the private agent_id(), whose doc (l.74) and decode_event_id's doc (l.83) point at encode_event_id, so doc and code diverge. Gating it #[cfg(test)] and repointing the doc links to agent_id is behaviour-preserving.
- **Impact**: It exports a public encoder that the daemon never calls. decode_event_id's doc names it as the writer of the format, but agent_id() is what actually writes ids, so the documented contract and the code path disagree.
- **Refactor direction**: Gate encode_event_id with #[cfg(test)] and point the doc links at agent_id, or have the production framing call encode_event_id so the documented encoder is the real one.
- **Severity & priority**: Low · priority 28 · confidence 0.85
- **Status**: fixed

### `r3-dead-daemon-4` — Test-only constants compiled into production

- **Category**: Dead code and unused artifacts
- **Pattern**: Test-only constants compiled into production
- **Location**: crates/overlord/src/supervisor/tickets.rs:49-71 IDLE_NUDGE, NUDGE_WINDOW, MAIN_WAIT_REMIND; crates/overlord/src/supervisor/pass.rs:48-55 INCIDENT_WINDOW
- **Evidence**: Four `pub const f64` values, each converting a `config::stored::*_MINUTES/_SECONDS` default to seconds under an `#[allow(clippy::as_conversions, clippy::cast_precision_loss)]`. Outside their definitions, `rg -w` finds them only in tests/supervisor.rs (imports at lines 26 and 31, then about 40 uses). Production reads the stored settings with their `*_MINUTES` defaults. The IDLE_NUDGE doc says it is 'what a test weighs its clock against'.
- **Verification**: tickets.rs:56/63/71 (IDLE_NUDGE, NUDGE_WINDOW, MAIN_WAIT_REMIND) and pass.rs:55 (INCIDENT_WINDOW) are pub f64 conversions with clippy allows. Excluding tests, rg finds no use beyond the definitions: production reads the *_SETTING keys with the *_MINUTES/_SECONDS defaults (e.g. supervisor/handlers.rs:45-46). Gating them #[cfg(test)] touches only tickets.rs and pass.rs, neither off-limits. They reference config/stored.rs (off-limits) but do not need it edited.
- **Impact**: Four non-gated pub items and four lint allowances exist only for one test file. A reader can take them for the values the supervisor runs on, when the stored settings are what it reads.
- **Refactor direction**: Mark the four constants (with their allows) `#[cfg(test)]`, or move the conversions into tests/supervisor.rs next to the tests that weigh against them.
- **Severity & priority**: Low · priority 28 · confidence 0.9
- **Status**: fixed

### `r3-state-daemon-3` — Process-wide convenience cache that short-circuits an injected dependency

- **Category**: State management
- **Pattern**: Process-wide convenience cache that short-circuits an injected dependency
- **Location**: crates/overlord/src/catalog.rs :: static CACHE (l.135), load_with (l.145-189)
- **Evidence**: `load_with(env, exec: &dyn Exec)` takes the `omp models --json` runner as a parameter. Before using it, the function returns the catalog from the process-global `static CACHE: Mutex<Option<(CacheKey, Instant, Catalog)>>` whenever the key matches: (models.yml path, mtime, size, omp program string) within CACHE_TTL = 30 s (l.165-171). `exec` is not part of the key, so two callers that pass different `Exec`s for the same models.yml get the first one's answer, and the injected seam is silently bypassed for 30 s. The cache is also shared by every Env in the process rather than owned by a daemon value.
- **Verification**: catalog.rs:135,165-171: CACHE key (path, mtime, size, program) excludes the exec passed to load_with, so a cached hit bypasses the injected exec for 30s; the process-global is shared by all Envs. Production has a single caller via load, so impact is small; fix (cache only in load, or a passed-in cache) is behaviour-preserving, though tests relying on the cache through load_with would need checking.
- **Impact**: The function's output depends on earlier calls through a hidden global rather than on its arguments. That defeats the `exec` seam it exposes for testing, and callers cannot reason about when omp actually runs.
- **Refactor direction**: Move the cache into a `CatalogCache` value owned by the daemon or swarm (the composition root) and pass it to `load`/`load_with`, or keep `load_with` uncached and cache only in `load`. Behaviour for the production caller (swarm/models.rs) stays the same.
- **Severity & priority**: Low · priority 28 · confidence 0.8
- **Status**: partly fixed: the process-wide cache stays for `load` (moving it to the composition root needs swarm/models.rs, not in this package)

### `r3-arch-orch-3` — Misplaced shared type: crate-wide future alias owned by the rpc backend, duplicated and shadowed elsewhere

- **Category**: Architecture coherence
- **Pattern**: Misplaced shared type: crate-wide future alias owned by the rpc backend, duplicated and shadowed elsewhere
- **Location**: crates/overlord/src/rpc/backend.rs:23 (pub type BoxFuture); swarm/tickets.rs:16 (HookFuture); usage/status.rs:26 (BoxFuture); importers e.g. swarm/{alerts,hooks,hung,idle,fallback,models,reconcile,restore,rules_pass,set_model,snapshot,checkout_guard,pr_facts}.rs, merge/pass.rs:38
- **Evidence**: rpc::backend::BoxFuture<'a,T> = Pin<Box<dyn Future<Output=Result<T,Error>>+Send+'a>> is imported by 50 non-test files in more than 20 subsystems (15 in swarm alone). Most use it for daemon pass traits (`fn run(&mut self, s: &Swarm) -> BoxFuture<'a, ()>`, swarm/alerts.rs:901, idle.rs:217) that have nothing to do with the RPC backend. swarm/tickets.rs:16 defines HookFuture with exactly the type BoxFuture<'a, ()> has. usage/status.rs:26 defines another `pub type BoxFuture<'a, T>` with Output = T (no Result), so one name means two types.
- **Verification**: rpc/backend.rs:23 defines BoxFuture (Output = Result). swarm/tickets.rs:16 HookFuture is the same type as BoxFuture<'a, ()>. usage/status.rs:26 defines a second BoxFuture with Output = T, so one name means two types. About 69 files import rpc::backend::BoxFuture, including off-limits ones (node/follow.rs, ci_main/pass.rs, merge/pass.rs, github_app/*), so the full move needs off-limits edits. The HookFuture replacement and the usage/status rename can be done safely now.
- **Impact**: Every pass and hook module depends on rpc for a generic type. The same alias is written out three times, and the two BoxFuture names silently differ, which misleads anyone who moves code between usage and the other modules.
- **Refactor direction**: Move the Result-returning alias to a neutral crate-level module (e.g. crate::future::BoxFuture), re-point the imports, replace HookFuture with it, and rename usage/status.rs's alias to a distinct name (e.g. PlainFuture) or switch it to the shared one.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: deferred: files held by other tickets during the scan

### `r3-arch-rustlib-5` — Low cohesion of the shared core crate: single-consumer daemon helpers (re-report of the non-deferred part of round-1 arch-rustlib-5)

- **Category**: Architecture coherence
- **Pattern**: Low cohesion of the shared core crate: single-consumer daemon helpers (re-report of the non-deferred part of round-1 arch-rustlib-5)
- **Location**: crates/overlord-core/src/lib.rs module list: ticket_card.rs (sole consumer overlord/src/api/transcript.rs:16), pyfloat.rs (overlord/src/date_parse.rs), lines.rs (overlord/src/rpc/supervisor/child.rs), poll.rs (overlord/src/jobs/queue.rs)
- **Evidence**: rg over all crates (tests excluded) finds exactly one consumer file in the overlord crate for each of these modules; overlord-db and the guard use none of them. ticket_card's doc claims it is shared by the ticket_card tool and both transcript mappings, but only api/transcript.rs imports it.
- **Verification**: Each of these core modules has one non-test consumer: ticket_card in api/transcript.rs:16, pyfloat in date_parse.rs:5, lines in rpc/supervisor/child.rs:11, and poll in jobs/queue.rs:22 (plus tests/jobs.rs:35). ticket_card.rs:1-2 overstates its sharing. Moving the modules is a behaviour-preserving relocation into files not listed in held3.tsv. The deferred placement part stays deferred.
- **Impact**: Every edit to a daemon-only helper recompiles overlord-db and all core dependants, and the crate boundary no longer tells a reader what is actually shared.
- **Refactor direction**: Move each into the module that uses it (ticket_card -> api/transcript, pyfloat -> date_parse, lines -> rpc/supervisor, poll -> jobs). The placement/overlord-node-proto part stays deferred.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r3-clarity-api-1` — Misleading names: inverted-sense boolean predicates in the push gate

- **Category**: Code clarity
- **Pattern**: Misleading names: inverted-sense boolean predicates in the push gate
- **Location**: crates/overlord/src/guard/host.rs:340-360 (HostProbe::protected_push, renumber_push), :532-542 (Probe impl); trait in crates/overlord-core/src/guard/mod.rs:255-272; consumer overlord-core/src/guard/rules/git.rs:1219
- **Evidence**: `protected_push(repo, branch) -> bool` returns true when the push MAY run (doc: 'Whether a plain git push to branch ... may run ... The default refuses it'); git.rs:1219 refuses on `!ctx.probe.protected_push(..)`. The name reads as the predicate 'is this a protected push', whose natural true would mean refuse. `renumber_push` likewise means 'may push for a renumber'. Meanwhile `ctx.protected_pushes` and `record_protected_push` use 'protected push' as a noun for pushes already allowed. The same word is a yes/no permission in one place and a list of events in another.
- **Verification**: Probe::protected_push/renumber_push return true when the push may run (doc at crates/overlord/src/guard/host.rs:337-339; refusal on !protected_push at overlord-core/src/guard/rules/git.rs:1219), and 'protected push' is also a noun in record_protected_push. The trait methods are documented and every caller uses them correctly, so this is a naming risk, not a live bug: low, not medium. The rename has to touch the trait in overlord-core/src/guard/mod.rs:258-270 (off-limits, guard-secret-scan-base #161) and the facts field in guard/facts.rs (#164), so it is not fixable safely now.
- **Impact**: This is a security gate. A new caller or rule that reads the name literally (`if probe.protected_push(..) { refuse }`) inverts authorisation and still compiles. Readers have to go to the doc comment to learn which way true points.
- **Refactor direction**: Rename the predicates to say they grant permission, e.g. `may_push_protected(repo, branch)` and `may_push_for_renumber(repo, branch)`, in the Probe trait, HostProbe, node_exec and the fakes. Keep `record_protected_push`/`protected_pushes` as the noun. The `facts.protected_push` field lives in guard/facts.rs, so its rename waits for that ticket.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: deferred: guard-secret-scan-base

### `r3-clarity-api-5` — Magic numbers: HTTP success range and process exit codes as bare literals

- **Category**: Code clarity
- **Pattern**: Magic numbers: HTTP success range and process exit codes as bare literals
- **Location**: cli/api.rs:60, cli/github.rs:34, cli/lavish.rs:134, cli/mcp_auth.rs:35, guard/host.rs:309 (`(200..300).contains(&status)`); cli/github.rs:234,257 and cli/secret.rs:433 (127); isolation/code_git.rs:142,193 (128 + signal, 128); rpc/supervisor/child.rs:103 (`code == 143`)
- **Evidence**: Five hand-written copies of the 2xx check. 127 ('command not found'), 128+signal (shell signal convention) and 143 (128+SIGTERM, i.e. 'stopped by our TERM') appear with no name or comment. child.rs:103 decides from `code == 143` whether the child ended because it was signalled.
- **Verification**: (200..300).contains(&status) is hand-written at cli/api.rs:60, cli/github.rs:34, cli/lavish.rs:134, cli/mcp_auth.rs:35 and guard/host.rs:309, plus more copies elsewhere. 127 appears bare at cli/github.rs:234,257 and cli/secret.rs:433, and 128 at isolation/code_git.rs:142,193. The evidence is overstated for rpc/supervisor/child.rs:103: code == 143 is explained in the doc comment at :96-97 and sits next to an explicit Signal::TERM check. A shared is_success helper and named exit-code consts would be behaviour-preserving.
- **Impact**: Readers must know the shell exit-code conventions to follow these branches. The 143 test silently depends on SIGTERM being signal 15 and on the child's shell reporting exits that way.
- **Refactor direction**: Add a `fn is_success(status: u16)` helper (or use http::StatusCode::is_success) and named consts such as `EXIT_NOT_FOUND = 127`, `EXIT_SIGNAL_BASE = 128` and `EXIT_TERMINATED = EXIT_SIGNAL_BASE + SIGTERM`.
- **Severity & priority**: Low · priority 25 · confidence 0.7
- **Status**: fixed

### `r3-clarity-rustlib-3` — Misleading docs: items defined by their removed TypeScript ancestor and 'Left out (removed with …)' history (round-1 clarity-rustlib-3 / r2-clarity-rustlib-1, still present in guard/** and exec.rs, both now free)

- **Category**: Code clarity
- **Pattern**: Misleading docs: items defined by their removed TypeScript ancestor and 'Left out (removed with …)' history (round-1 clarity-rustlib-3 / r2-clarity-rustlib-1, still present in guard/** and exec.rs, both now free)
- **Location**: crates/overlord-core/src/guard/mod.rs:13-16,124,134,303,314; guard/rules/context.rs:4-10,47,150-155,169,244,274,286; guard/rules/dispatch.rs:4-5,408,523-527,582-587; guard/rules/gh.rs:4,91; guard/builds.rs:5-6,69; guard/path.rs:1-2; exec.rs:28 ('The TS `AbortSignal`'), 236 ('`run.ts`'s `Run`'), 334-335, 519
- **Evidence**: rg 'TS\b' (non-test) counts 10 in context.rs, 9 in dispatch.rs, 5 in guard/mod.rs, 5 in programs.rs, 6 in http.rs, 4 in exec.rs. Examples: context.rs:274 '/// TS `copyDefs`: a copy whose maps…', context.rs:286 '/// TS `replaceDefs`…', builds.rs:69 '(TS `table[name] === true`)', guard/mod.rs:13 '//! Left out (removed with the pipeline and the coordinator): the rules `pipeline-push`, `pipeline-pr`…', exec.rs:236 'Runs a command: `run.ts`'s `Run`'. No TS guard or run.ts source exists in the repo.
- **Verification**: The TS-referenced docs exist: context.rs:4,10,47,150,155,169,244,274,286, dispatch.rs:4-5,408,523,582, builds.rs:5-6,69, path.rs:1-2 and exec.rs:2,28,86,234,519. Among them are 'Left out (removed with the pipeline)' at context.rs:10 and run.ts references in exec.rs. guard/mod.rs:13-16 is off-limits (guard-secret-scan-base) and must be deferred. Every other cited file is free, and comment-only edits change no behaviour.
- **Impact**: Readers (agents) of the security-relevant checker and the process runner are told what an item corresponded to in code that no longer exists, plus lists of removed rules, instead of the item's present contract; it invites searches for nonexistent files.
- **Refactor direction**: Comment-only: restate each doc as the present contract, drop the 'Left out (removed with …)' paragraphs, keep TS mentions only where they pin a byte-compatible behaviour (code.rs:4 UTF-16 note, json.rs, compare.rs, pyfloat.rs, redact.rs) and in test-oracle comments.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: partly fixed: guard/mod.rs deferred (guard-secret-scan-base)

### `r3-clarity-web-1` — Inconsistent terminology: one work item is 'task', 'ticket' and 'subject', housed under features/sessions/ (residual of r2-clarity-web-3, partly fixed)

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: one work item is 'task', 'ticket' and 'subject', housed under features/sessions/ (residual of r2-clarity-web-3, partly fixed)
- **Location**: web/src/features/sessions/ (TicketsPage.tsx:35-45 TicketsPage, TicketPanel.tsx:259, TaskMenu.tsx:54-67, columns.tsx:79-578); web/src/features/chat/TaskLink.tsx:22 (TaskLink), TaskText.tsx:9 (TaskChip)
- **Evidence**: The route is /tasks and TicketsPage.tsx:113 names the table `tasks`, yet the component is `TicketsPage` and its doc (35-41) speaks of 'one flat table of the tickets' while the page title is 'Tasks'. TaskMenu takes `ticket: TableTicket`; TaskLink/TaskChip take `task` of the same TableTicket type; the row field is `row.subject` (23 uses in columns.tsx, 7 in TicketsPage.tsx, `const s: TableTicket = row.subject` in TicketPanel.tsx:259). All of these live in a directory named `sessions`, while TicketsPage's own doc says 'No row is a session'. Round 2 renamed TaskMenu's locals but left the directory move and the mixed names.
- **Verification**: Mixed vocabulary is real: TicketsPage.tsx:33-45 doc says Tasks page/tickets, TaskLink.tsx:7/22 and TaskText.tsx:9 take `task` typed TableTicket, TicketPanel.tsx:259 uses row.subject, all under features/sessions. Naming friction only, so low; directory move touches many imports and subject field lives outside the slice, so only prop/local renames are safely fixable.
- **Impact**: Three names (plus a misleading directory) for one entity across ~8 files; a reader searching for the Tasks page or the ticket panel must know all four words, and it is unclear whether 'subject' and 'ticket' differ.
- **Refactor direction**: Pick the code term (vocab.ts keeps `ticket` as the internal id): rename TaskLink/TaskChip props `task`->`ticket` (or the reverse consistently), rename `s` in TicketPanel to `ticket`, and move TicketsPage/TicketPanel/TicketHistory/TicketLinks/TaskMenu/columns to features/tickets/ via lsp rename_file; the `subject` field rename lives in packages/core/src/sessions/rows.ts (out of this slice) and can follow.
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: partly fixed: TicketPanel local `s`→`ticket` done; `task` props of TaskLink/TaskChip are in features/chat (R3FixWebChat's), the directory move and the `subject` field rename touch many imports and packages/core (out of scope)

### `r3-clarity-web-6` — Magic numbers in chart layout logic

- **Category**: Code clarity
- **Pattern**: Magic numbers in chart layout logic
- **Location**: web/src/features/usage/ForecastPlot.tsx:93-99 (Axes)
- **Evidence**: `(chart.right - chart.left) / 7 < 34 ? 2 : 1` and `x - chart.x(forecast.start) >= 28 && x <= chart.right - 18` use three unnamed px values (34 min day spacing, 28/18 label clearances) while the same file names its other px values (CHIP_GAP_PX, LOCK_LABEL_PX, SLIDE_PX at 20-24).
- **Verification**: ForecastPlot.tsx:94,99 use unnamed 34/28/18 while the file names CHIP_GAP_PX, LOCK_LABEL_PX, SLIDE_PX (20-24). Safe to name.
- **Impact**: A reader cannot tell what 34/28/18 protect (label width? edge chip?) without measuring the render.
- **Refactor direction**: Name them alongside the existing *_PX constants (e.g. MIN_DAY_SPACING_PX, DAY_LABEL_LEFT_PX, DAY_LABEL_RIGHT_PX).
- **Severity & priority**: Low · priority 25 · confidence 0.9
- **Status**: fixed

### `r3-complex-daemon-6` — Per-line SQL state machine inside a transaction (read-modify-write with 4 queries)

- **Category**: Appropriate complexity
- **Pattern**: Per-line SQL state machine inside a transaction (read-modify-write with 4 queries)
- **Location**: crates/overlord/src/watcher/store.rs record_success (269-356)
- **Evidence**: 88 lines, ~31 branch points: one `db.tx` closure that selects previous state, UPDATE guarded by EXISTS, returns early if updated==0, builds two SummaryState structs, appends history entry, selects last watcher_history row, parses JSON again, computes `worth` with a 3-way condition, conditionally INSERTs. TicketState is deserialized from JSON twice per call from two tables.
- **Verification**: record_success (crates/overlord/src/watcher/store.rs:269-356) holds three concerns in one tx closure: the guarded UPDATE, the summary-history append (l.311-322) and the throttled watcher_history insert (l.323-342). It deserializes TicketState twice, from two tables. The '~31 branch points' figure is overstated. Extracting a pure moved_enough() and small helpers called inside the same tx would preserve behaviour.
- **Impact**: Three independent concerns (state write, ticket-history append, throttled watcher_history point) share one closure and variable scope; each is testable only through the combined call.
- **Refactor direction**: Split into `write_state(db,...)->bool`, `append_summary_history(db,key,slug,previous,state,now)` and `maybe_record_point(db,...)`, each a small fn called from the tx; hoist the `worth` predicate to a pure `fn moved_enough(last:Option<&TicketState>, now:&TicketState)->bool`.
- **Severity & priority**: Low · priority 25 · confidence 0.7
- **Status**: fixed

### `r3-complex-daemon-9` — Deeply nested match returning triplicated tuples with cursor writes

- **Category**: Appropriate complexity
- **Pattern**: Deeply nested match returning triplicated tuples with cursor writes
- **Location**: crates/overlord/src/watch429/pass.rs mac_read (167-248)
- **Evidence**: 82 lines, 15 branches, 3 string-keyed persistent cursors (`mac:failures`, `mac:why`, `mac:seq`, `mac:errors`, `mac:last-run`) read and written ad hoc via `number()`/`set_cursor` in five places, a float equality compare guarded by `#[allow(clippy::float_cmp)]` ('compared as TS compares it'), and a closure `state` shadowed by a struct literal in one arm.
- **Verification**: watch429/pass.rs:159-248: number() parses cursors to f64, mac:* keys read/written in several places, float equality under #[allow(clippy::float_cmp)] at ~216. Real maintenance cost; no failing behaviour shown, not a BUG.
- **Impact**: State is a stringly-typed map with f64 counters; a typo in a cursor key silently reads 0.0. Counting failures with f64 `==` is a workaround for a ported convention.
- **Refactor direction**: Load a `MacCursor{failures:u32,why,seq,errors,last_run}` struct once, return updated struct from the match arms, and write it back in one `store_mac(db,key,&cursor)`; use integer failure count.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: partly fixed: the failure count stays f64 (an integer count would read a hand-written fractional cursor differently: behaviour change)

### `r3-complex-daemon-10` — Sequential function with nested block-expression tuple destructuring and 7-arm ownership of two DB scopes

- **Category**: Appropriate complexity
- **Pattern**: Sequential function with nested block-expression tuple destructuring and 7-arm ownership of two DB scopes
- **Location**: crates/overlord/src/sweeper/pass.rs sweeper_pass (103-180)
- **Evidence**: 78 lines, 20 branches, a closure `finish` capturing d/told that is invoked on five exit paths, a `#[allow(clippy::as_conversions,cast_precision_loss)]` local, a nested `match &session {None=>false, Some(row)=>match previous_run(..)}` and three separate lock scopes.
- **Verification**: sweeper/pass.rs:102-180: finish closure (133-137) used on five exits, nested match over session/previous_run, #[allow(as_conversions,cast_precision_loss)] at 120-124. Structure issue, not a BUG.
- **Impact**: Mixed levels: settings reads, previous-run handling, notice formatting and bookkeeping in one body; the `finish` closure hides that every skip path persists a run record.
- **Refactor direction**: Make `plan(d)->Plan{Skip(reason)|Hand(rows)|Going(run)}` pure-ish, and `execute(plan)` perform the tell and bookkeeping; recheck_seconds becomes a helper `minutes_to_seconds`.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: fixed

### `r3-complex-daemon-12` — Repeated 7-parameter signatures along one call chain

- **Category**: Appropriate complexity
- **Pattern**: Repeated 7-parameter signatures along one call chain
- **Location**: crates/overlord/src/config/settings.rs static_write (510), set_setting (609), plan_set (623), finish (587); vigie/handoff.rs hand_off (133); secrets/store.rs write_on (283, 8 params) and record (243, 7); lavish/runtime.rs watch_exit (625)
- **Evidence**: (db, env, key, id, value, v:&Vocabulary, now) is passed unchanged through four functions in settings.rs; secrets::store::write_on takes (conn, scope, name, sealed, hint, ts, PutKind, by) = 8 params, called with the same shape from self_service::apply.
- **Verification**: settings.rs 510/587/609/623 chain is real but settings.rs is held by server-chrome-live-view (deferred). secrets/store.rs:283 write_on has 8 params and already carries #[allow(too_many_arguments)]; vigie/handoff.rs:133 and lavish/runtime.rs:625 are also long. Non-settings parts are fixable; the settings part is not.
- **Impact**: Seven positional values of mostly &str/f64 types: easy to transpose `key`/`id`/`value`; every new context value needs edits across four signatures.
- **Refactor direction**: Introduce a `WriteCtx<'a>{db,env,key,v,now}` for the settings write chain and a `SecretWrite<'a>{scope,name,sealed,hint,kind,by}` for write_on.
- **Severity & priority**: Low · priority 25 · confidence 0.7
- **Status**: deferred: server-chrome-live-view

### `r3-complex-rustlib-5` — High parameter count, positional args of same type

- **Category**: Appropriate complexity
- **Pattern**: High parameter count, positional args of same type
- **Location**: crates/overlord-core/src/ticket_history.rs: slot_event_entry (289-368), merge_event_entry (243-285), review_entry (372); crates/overlord-core/src/guard/mod.rs: traced_bash (483, 7 params), bash_verdict (502, 7 params), check_code (527, 6); crates/overlord-core/src/http.rs: send_over_the_network (598, 6)
- **Evidence**: slot_event_entry has 7 params (ts: f64, kind: &str, detail: &str, slot_no: i64, repo: &str, pr: Option<i64>, source) of which four are adjacent &str/ints; merge_event_entry 6 and review_entry 6 params with kind/detail/repo/verdict/note all &str. slot_event_entry itself is 81 lines, cc≈21: a 17-arm string match on `kind` repeating `detail.trim()` and `if detail.trim().is_empty()` in the same shape as merge_event_entry's 'revoked'. guard/mod.rs traced_bash and bash_verdict take 7 params, passing the same context through a chain of 4 wrappers (classify_bash/check_bash/traced_bash/bash_verdict).
- **Verification**: slot_event_entry (crates/overlord-core/src/ticket_history.rs:289-368) takes 7 params; merge_event_entry (243) and review_entry (372) take 6 each, with adjacent &str args. The 'revoked' trim/is_empty shape is repeated at 266-272 and 317-323. The match is a flat kind-to-text table, so this is friction (low), not complexity. merge_event_entry and review_entry are called from the frozen backfill (history.rs:214, 235), so their signatures cannot change. The guard/mod.rs part (traced_bash, bash_verdict) is in an off-limits file (guard-secret-scan-base). slot_event_entry (caller merge/slots/rows.rs:445) and the revoked helper can be refactored safely.
- **Impact**: Swappable same-typed args (kind/detail/repo) compile when transposed; every new event kind edits an 80-line match.
- **Refactor direction**: Introduce an `Event<'a> {ts, kind, detail, source}` struct (and a `Slot<'a>{no, repo, pr}`); make the kind a typed enum parsed once from the stored string; share a `revoked_text(subject, detail)` helper. For guard/mod.rs pass one `BashCall` struct through the wrappers.
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: partly fixed

### `r3-complex-rustlib-8` — Long function with early-continue state machine

- **Category**: Appropriate complexity
- **Pattern**: Long function with early-continue state machine
- **Location**: crates/overlord-core/src/guard/shell.rs: Parser::pieces (1078-1167), nesting (478-556), param (1188-1340)
- **Evidence**: pieces: 90 lines, depth 7, a `match` whose arms either `continue` after mutating `text` or produce a `Segment`; the TildeExpansion arm is a 6-case nested match inside, inline. param is a 156-line function (rustc-measured by brace span; large match over parameter expansion forms). nesting() 79 lines cc≈25 depth 6.
- **Verification**: Parser::pieces (shell.rs:1078-1167) is 90 lines. Its match arms mix text-pushing `continue` arms with Segment-producing arms, and the tilde arm holds an inline 6-case nested match. param (shell.rs:1188-1345) is about 156 lines. The flush invariant does hold today: the DoubleQuoted arm flushes itself and every Segment arm reaches the shared flush at :1162-1163, so this is a comprehension cost, not a bug. Extracting `tilde_text` and the escape handling preserves behaviour; splitting param is optional because it is one flat match over enum variants.
- **Impact**: Mixed control flow (continue-vs-value arms) hides the invariant that text must be flushed before every pushed Segment; adding a WordPiece variant requires understanding both.
- **Refactor direction**: Extract `tilde_text(&TildeExpr) -> String` and `escape_text`; make arms return an enum Piece{Text(&str), Seg(Segment), Nested} so flush logic lives in one place; split param by expansion kind.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: partly fixed: param and nesting left

### `r3-complex-web-5` — Long component with repeated inline menu construction

- **Category**: Appropriate complexity
- **Pattern**: Long component with repeated inline menu construction
- **Location**: web/src/features/sessions/TaskMenu.tsx:54-250 TaskMenu
- **Evidence**: ~195 lines, ~9 decision points, nested DropdownMenu/Sub/Group depth >6 JSX levels, several inline prompt({act, confirm, description, fields, title}) calls built in onClick closures (confirmAside plus direct-steer variants)
- **Verification**: TaskMenu (web/src/features/sessions/TaskMenu.tsx:54-250) has seven prompt({...}) call sites (71,127,144,164,191,212,239) inside deep DropdownMenu nesting. Part of the repetition is already factored (asideAct at :33, confirmAside at :70), and the remaining prompts differ in fields/actions, so a data-driven catalogue helps only moderately. Safe to refactor; low severity.
- **Impact**: The action catalogue is buried in JSX nesting; each menu action repeats the prompt-config shape
- **Refactor direction**: Describe actions as data (list of {label, prompt config}) built by pure helpers and map them into menu items
- **Severity & priority**: Low · priority 25 · confidence 0.65
- **Status**: fixed

### `r3-complex-web-8` — Long closure-based installer with mutable shared state

- **Category**: Appropriate complexity
- **Pattern**: Long closure-based installer with mutable shared state
- **Location**: web/src/features/artifacts/kit/bridgeCore.ts:168-307 install; web/src/features/plugins/kit/bridgeCore.ts:164-249 install
- **Evidence**: artifact install ~139 lines, ~22 decision points, 4 mutable let variables (citing, pressed, settle, reported) shared by 5+ event listeners (message, keydown, mouseup, selectionchange...) with if/else-if chains on message type; plugin install 85 lines, ~19 decision points
- **Verification**: Both install() functions exist with the cited shape (artifacts/kit/bridgeCore.ts:168-307 with lets citing/pressed/settle/reported at :178-181; plugins/kit/bridgeCore.ts:164-249). The complexity claim is overstated: each listener is short, and the artifact message dispatch is a 3-branch else-if (:185-195). The plugin chain (:213-240) has 5 branches with guard predicates, and its init branch must be checked before the theme branch, so a handler table must keep that order. A behaviour-preserving extraction is feasible but low value; this is a refactor, not a bug.
- **Impact**: Order-dependent listener state is untestable per listener; message dispatch is an if/else chain
- **Refactor direction**: Replace the else-if chains with a handler table keyed by message type and move citing/pressed/settle state into a small class or closure object with named methods
- **Severity & priority**: Low · priority 25 · confidence 0.7
- **Status**: fixed

### `r3-dead-api-4` — Unreferenced export (test-only method)

- **Category**: Dead code
- **Pattern**: Unreferenced export (test-only method)
- **Location**: crates/overlord/src/cli/mod.rs Registry::paths (l.534-540) and its helper collect_paths
- **Evidence**: Registry::paths has two callers: cli/mod.rs:1097, inside the #[cfg(test)] module that starts at l.953, and src/tests/cli.rs:271. No production code calls it. The method itself is ungated pub.
- **Verification**: Registry::paths (cli/mod.rs:535) and collect_paths (l.455) have callers only at cli/mod.rs:1097 (test module) and src/tests/cli.rs:271. No production code calls them. Gating both #[cfg(test)] is safe, provided collect_paths has no other production caller; the grep shows none.
- **Impact**: A command-tree walk (paths plus collect_paths) is compiled into the shipped binary only to serve tests. Its doc ('in TS order') suggests the web client or TS parity depends on it at runtime, which is not the case.
- **Refactor direction**: Mark Registry::paths and collect_paths #[cfg(test)], or move them into the test support module.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r3-design-api-3` — Duplicated logic (DRY): two pairs of identical route seams for one dependency each

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): two pairs of identical route seams for one dependency each
- **Location**: crates/overlord/src/api/routes/skills.rs:19-30 SkillsSeams; api/routes/plugins.rs:36-47 PluginsSeams; api/routes/settings.rs:50-60 SettingsSeams; api/routes/setup.rs:24-34 SetupSeams; api/mod.rs:76-85 Seams
- **Evidence**: SkillsSeams and PluginsSeams are the same struct (`exec: Option<Arc<dyn Exec>>`) with the same `exec(&self, env)` body defaulting to `RealExec::new(env.clone())`; both stand for 'how omp is run'. role_access.rs:67 reaches into `seams.skills.exec` while plugins/api.rs:197 and plugins/github.rs:310 use `seams.plugins.exec`, so which seam fakes omp depends on the route group. SettingsSeams and SetupSeams are likewise identical (`fetch_catalog: Option<CatalogFn>` plus a hand-written Debug); tests set only `seams.settings.fetch_catalog` (tests/api_settings.rs:150, api_session_reads.rs:56) and nothing anywhere sets `seams.setup.fetch_catalog`.
- **Verification**: SkillsSeams (skills.rs:20-30) and PluginsSeams (plugins.rs:37-47) are identical `Option<Arc<dyn Exec>>` seams; role_access.rs:67 uses the skills one while plugins/api.rs:197 uses the plugins one. SettingsSeams (settings.rs:50-60) and SetupSeams (setup.rs:24-34) are identical catalog seams, and no code sets seams.setup.fetch_catalog. The duplication is real but each struct is tiny and only test injection is affected, so this is low severity. Unifying them means removing fields from Seams in api/mod.rs:76-90, which is off-limits (server-chrome-live-view).
- **Impact**: One dependency has two injection points: a test faking omp or the model catalog must know which route group reads which copy, and a route using the other copy silently runs real omp / fetches the real catalog.
- **Refactor direction**: Keep one `omp_exec` seam and one `fetch_catalog` seam on `Seams` (or on a shared struct) and point skills, plugins, role_access, settings and setup at them; delete the duplicate structs and their Debug impls.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: deferred: server-chrome-live-view

### `r3-design-web-3` — Duplicated logic (DRY): two Kbd components plus raw <kbd> elements

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): two Kbd components plus raw <kbd> elements
- **Location**: web/src/components/ui/kbd.tsx (Kbd, l.3) vs web/src/features/chat/ComposerHint.tsx (Kbd, l.9-27); raw <kbd> at features/asks/AskDialog.tsx:181 and features/chat/AskCard.tsx:197
- **Evidence**: Two primitives with the same name and role but different styling (ui/kbd: h-5 min-w-5 bg-muted font-mono; ComposerHint: border-b-2 bg-card px-1 pointer-coarse:hidden). Importers split: ActionButton, GhostText, PopoverSurface, Underline use the chat one; SettingsNav, SettingsPage, BrandZone use ui/kbd. AskDialog and AskCard hand-style a third form with `font-sans font-normal`/`max-sm:hidden`.
- **Verification**: Two components share the name Kbd (components/ui/kbd.tsx:3 and chat/ComposerHint.tsx:9), and raw <kbd> elements remain at AskDialog.tsx:181 and AskCard.tsx:197. The ComposerHint variant is deliberately different: its docstring at ComposerHint.tsx:5-8 explains the pointer-coarse:hidden rule. Merging the styles would change what users see, so this is a naming and consistency issue, not medium. A behaviour-preserving fix renames the chat variant or adds it as a variant of ui/kbd with the same classes.
- **Impact**: Key hints look different across the app and a change to the keycap style must be found in four places; the touch-screen hiding rule lives only in the chat variant.
- **Refactor direction**: Keep components/ui/kbd.tsx as the one keycap, add the pointer-coarse hiding as a variant/prop, delete ComposerHint's Kbd and replace the raw <kbd> uses.
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: partly fixed: the raw `<kbd>` in AskDialog/AskCard's Send button kept (declined: behaviour change)

### `r3-design-web-8` — SRP: feature files mixing list, menu, dialog and body rendering

- **Category**: Design principle adherence
- **Pattern**: SRP: feature files mixing list, menu, dialog and body rendering
- **Location**: web/src/features/inbox/followups.tsx (761 lines: FollowupList l.85, FollowupItem, FollowupButtons l.305, FollowupMenuItems l.472, FollowupDialog l.510, AnswerBody l.560, CalendarBody l.686); web/src/features/usage/Usage.tsx (637 lines: AccountRow, useAccountMoves l.236, AddAccountDialog l.453, Details l.375, Usage l.550)
- **Evidence**: followups.tsx holds the inbox list rows, the action buttons, the overflow menu items, the answer dialog, and two answer-body renderers (diff Lines and CalendarBody) in one module with ~20 top-level declarations; Usage.tsx holds account-ordering logic (useAccountMoves), the add-account form dialog and the usage page. Each module has several unrelated reasons to change.
- **Verification**: The cited declarations exist at the stated lines: web/src/features/inbox/followups.tsx holds the list (FollowupList l.85, FollowupItem l.126), buttons/menu (FollowupButtons l.305, FollowupMenuItems l.472), the dialog (FollowupDialog l.510) and two body renderers (AnswerBody l.560 with Lines l.661, CalendarBody l.686) in ~761 lines; web/src/features/usage/Usage.tsx (~638 lines) mixes useAccountMoves l.236, AddAccountDialog l.453 and the page Usage l.550. The pieces all serve one feature each, so this is size/navigation friction rather than unrelated concerns; low is right. Splitting along these seams with the exported names re-exported (FollowupList, FollowupMenuItems, FollowupDialog, Usage) preserves behaviour; neither file is off-limits.
- **Impact**: Edits to the dialog bodies and to the list row collide in one file; navigation and review cost grows with size.
- **Refactor direction**: Split along existing seams: followups/{List,Dialog,AnswerBody,CalendarBody}.tsx and usage/{AccountRow,AddAccountDialog,useAccountMoves}.ts(x).
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: fixed

### `r3-state-daemon-2` — Mutable global read through a no-parameter function, bypassing an existing injectable seam (re-report of round-1 state-daemon-2, now free)

- **Category**: State management
- **Pattern**: Mutable global read through a no-parameter function, bypassing an existing injectable seam (re-report of round-1 state-daemon-2, now free)
- **Location**: crates/overlord/src/omp.rs :: static READY, ready, refresh_readiness (l.224-246); crates/overlord/src/api/mod.rs l.370; crates/overlord/src/daemon/mod.rs l.600, l.606
- **Evidence**: `static READY: LazyLock<Mutex<Result<(), String>>>` starts as `Err("omp not checked yet")`. It is written by `refresh_readiness(env)`, which the daemon calls once at start and then on a loop (daemon/mod.rs:600, :606). It is read by the zero-argument `ready()`, which api/mod.rs:370 installs as `deps.seams.health = HealthCheck(Arc::new(crate::omp::ready))`. The API already has an injectable `HealthCheck` seam, but the real value lives in a process global.
- **Verification**: omp.rs:224-246 READY static is written by refresh_readiness (daemon/mod.rs:600,606) and read via ready() wired at api/mod.rs:370. A fix needs an edit to api/mod.rs, which is held by server-chrome-live-view, so not safely fixable now.
- **Impact**: `/healthz` reports hidden process state. Two daemon instances in one process (in-process daemon tests) share and overwrite one readiness value. The writer and reader are coupled only through the static.
- **Refactor direction**: The daemon creates an `Arc<Mutex<Result<(), String>>>` (or a small `Readiness` type) at start. `refresh_readiness(env, &readiness)` writes it, and the `HealthCheck` closure in api/mod.rs captures a clone. Remove `READY` and `ready()`.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: deferred: server-chrome-live-view

### `r3-state-web-2` — Mutable globals: a localStorage setting store kept outside the shared storedSetting helper, with its own cross-tab wiring

- **Category**: State management
- **Pattern**: Mutable globals: a localStorage setting store kept outside the shared storedSetting helper, with its own cross-tab wiring
- **Location**: web/src/lib/keys.ts:34-52 (singleKeys, subscribeSingleKeys, useSingleKeys); packages/core/src/keys.ts createSingleKeysSwitch (held, flipped); web/src/lib/storedSetting.ts storedSetting
- **Evidence**: Round 2 (r2-state-web-2) consolidated localStorage-backed module stores into lib/storedSetting.ts (cats, roster, reading, colour themes use it, with followOtherTabs for cross-tab). lib/keys.ts still builds the 'keys.single' switch at module load from createSingleKeysSwitch(browserStore), which carries its own listener Set and a mutable `held` fallback, and subscribeSingleKeys adds its own window 'storage' listener per subscriber that fires on any key's change (no key filter, unlike followOtherTabs).
- **Verification**: web/src/lib/keys.ts:34-52 builds the 'keys.single' switch with createSingleKeysSwitch (packages/core/src/keys.ts:19-38), which has its own listener Set and `held` fallback. Every subscriber adds an unfiltered window 'storage' listener, while storedSetting.followOtherTabs filters by key (web/src/lib/storedSetting.ts:23-28). The only functional cost is extra snapshot reads: the snapshot is a boolean, so it causes no re-render. It is a consistency issue, not a bug, and its only consumer is web. The fix can preserve behaviour (key-filtered listener or storedSetting plus a held fallback), but it must move rather than delete the core keys.test.ts coverage if the core helper goes away.
- **Impact**: Two conventions for the same kind of state: a reader looking for persisted settings in storedSetting misses this one, and cross-tab behaviour differs (re-reads on every storage event vs. key-filtered).
- **Refactor direction**: Express the switch with storedSetting(['keys.single'], ([raw]) => raw !== '0') plus a visit-only fallback when write returns false, call followOtherTabs once, and drop the per-subscriber 'storage' listener; behaviour (on by default, refused store keeps the visit's choice) is preserved.
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: fixed

### `r3-arch-daemon-3` — Circular dependency api <-> lavish through auth internals

- **Category**: Architecture coherence
- **Pattern**: Circular dependency api <-> lavish through auth internals
- **Location**: crates/overlord/src/lavish/capability.rs:13-14 (use crate::api::auth::base64url; use crate::api::auth::sessions::live_session), :93, :127; lavish/service.rs:17 (api::{ApiDeps, ApiError}); reverse edges api/mod.rs:46,131,339, api/routes/artifacts.rs:17-18, api/actions.rs:88
- **Evidence**: lavish (artifact service) imports the api layer's auth internals (passkey web-session lookup live_session, base64url) and api's ApiDeps/ApiError, while api imports lavish::{Lavish, watch, proxy, service, store}. The same pattern: retention.rs:21 and terminal/mod.rs:28 import crate::api::auth::audit, so daemon subsystems reach into api::auth for primitives (audit log, base64url, session validity) that are not HTTP concerns.
- **Verification**: lavish/capability.rs:13-14 imports api::auth::{base64url, sessions::live_session}, and lavish/service.rs:17 and proxy.rs:16 import api types, while api imports lavish: a module cycle within one crate. api::auth::audit is also used by retention.rs:21, terminal/mod.rs:28 and many cli files. service.rs is the artifact HTTP handler, so ApiError there is natural; the real smell is the auth primitives living in api. Moving base64url and live_session is feasible without held files; moving audit would touch off-limits cli/{node,credential}.rs, so that part is not safely fixable now.
- **Impact**: lavish's capability store cannot be reused or tested without the api crate module and its auth tables; a change to api::auth's session model ripples into lavish (and plugins via the shared Capabilities). The api<->lavish cycle blurs which layer owns the web-session check.
- **Refactor direction**: Move the non-HTTP auth primitives (base64url, live_session, audit) to a neutral module (e.g. crate::auth or store::web_sessions) that both api and lavish/terminal/retention depend on; have lavish::service return its own error type converted to ApiError in api/routes/artifacts.rs.
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: partly fixed: live_session via re-export; lavish::service keeps ApiError

### `r3-clarity-daemon-2` — Inconsistent terminology: stall / hung / stuck / stagnant name different subjects without saying which

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: stall / hung / stuck / stagnant name different subjects without saying which
- **Location**: crates/overlord/src/config/stored.rs: STUCK_SETTING (146, 'supervisor.stuck-minutes'), STALL_HUNG_SETTING (152), STALL_PROGRESS_SETTING (156), STALL_HELD_SETTING (314), STALL_HUNG_SESSION_SETTING (338)
- **Evidence**: STALL_HUNG_SETTING ('supervisor.stall.hung-minutes', minutes) is about a run_process run (doc 151), while STALL_HUNG_SESSION_SETTING ('supervisor.stall.hung-session-seconds', seconds) is about a session (used by swarm/hung.rs:58); STUCK_SETTING under the supervisor namespace is a pull request waiting to merge (doc 290, Section::Merge at 1006, read in supervisor/tickets.rs:698); STALL_PROGRESS reads 'stagnant' (doc 154). Four words, two units, and the subject (run, session, ticket, change) is absent from three of the five names.
- **Verification**: STALL_HUNG_SETTING (stored.rs:152, run_process, minutes), STALL_HUNG_SESSION_SETTING (stored.rs:338, session, seconds) and STUCK_SETTING (stored.rs:146, an undocumented supervisor key read as a merge wait) do leave the subject out of the name, and the keys also differ in unit. The mismatch is only in names, so low, not medium. The constants live in off-limits config/stored.rs and are imported by off-limits config/settings.rs:36.
- **Impact**: Readers cannot tell from STALL_HUNG_* which one applies to sessions vs processes, nor that STUCK is a merge concept; picking the wrong constant compiles and silently uses another threshold and unit.
- **Refactor direction**: Name each constant by its subject: RUN_HUNG_MINUTES_SETTING, SESSION_HUNG_SECONDS_SETTING, MERGE_STUCK_SETTING, SESSION_STAGNANT_SETTING, HELD_TICKET_STALL_SETTING; stored key strings unchanged.
- **Severity & priority**: Low · priority 22 · confidence 0.8
- **Status**: deferred: files held by other tickets during the scan

### `r3-clarity-orch-6` — Same function name, different concepts: two private `is_name` validators; the session-name pattern is spelled again in an error message

- **Category**: Code clarity
- **Pattern**: Same function name, different concepts: two private `is_name` validators; the session-name pattern is spelled again in an error message
- **Location**: crates/overlord/src/merge/policy.rs:30 (is_name) and 34-45 vs 87-97 (parse_accounts / github_accounts); crates/overlord/src/swarm/names.rs:118-124 (is_name); swarm/restart.rs:54
- **Evidence**: merge/policy.rs::is_name accepts a GitHub owner or account (any non-blank word without / = ,). swarm/names.rs::is_name accepts a session name (^[A-Za-z][A-Za-z0-9_-]{0,63}$). Both are called bare at their sites. restart.rs:54 copies the regex and its 63/64 bound into the refusal text instead of deriving it from names.rs. In policy.rs, github_accounts (87-97) re-parses the owner=account pairs inline (split_once('='), trim, is_name), duplicating parse_accounts (34-45).
- **Verification**: merge/policy.rs:30 defines is_name for GitHub owners and accounts, and swarm/names.rs:119 defines is_name for session names with the ^[A-Za-z][A-Za-z0-9_-]{0,63}$ rule. The restart.rs:54 refusal text copies that pattern by hand. github_accounts (policy.rs:87-97) repeats the split_once('=')/trim/is_name logic of parse_accounts (34-45). None of these files are on held3.tsv. Rewriting github_accounts as filter_map over parse_accounts' Ok values keeps its skip-invalid behaviour.
- **Impact**: A reader who greps `is_name` finds two unrelated rules. Changing the session-name bound requires editing a doc comment, the length check and a string copy in another module. The accounts parsing rule lives in two places.
- **Refactor direction**: Rename them to is_github_owner (policy.rs) and is_session_name (names.rs). Export a SESSION_NAME_PATTERN const from names.rs for the doc and the restart.rs message. Have github_accounts call parse_accounts per entry (filter_map over the Ok values) so the pair rule lives once. Behaviour unchanged.
- **Severity & priority**: Low · priority 22 · confidence 0.9
- **Status**: fixed

### `r3-arch-daemon-4` — Shared infrastructure owned by a feature module (plugins depends on lavish)

- **Category**: Architecture coherence
- **Pattern**: Shared infrastructure owned by a feature module (plugins depends on lavish)
- **Location**: crates/overlord/src/plugins/mod.rs:28,41,53 (lavish::capability::Capabilities<PluginGrant>); crates/overlord/src/plugins/frame.rs:26,84 (lavish::adapter::STRICT); provider crates/overlord/src/lavish/capability.rs:58-80, lavish/adapter.rs:379
- **Evidence**: lavish/capability.rs's doc says Capabilities is generic and also serves 'a plugin screen's in crate::plugins::frame'; plugins holds Capabilities<PluginGrant> and percent-encodes frame paths with lavish::adapter::STRICT (an artifact-adapter constant). The generic capability store and the encode set live inside the artifact feature; the TTL is even read from lavish's `lavish.capability-ttl-seconds` setting (capability.rs:26-38) for plugin screens.
- **Verification**: plugins/mod.rs:28 uses lavish::capability::Capabilities, and plugins/frame.rs:26,84 percent-encodes paths with lavish::adapter::STRICT. frame.rs:84 repeats the per-segment encode of lavish/proxy.rs:122. capability.rs:1-5 documents the sharing as intentional, and the TTL comes from the lavish-named setting (l.26-38), so this is placement and naming friction, not a defect with runtime impact. Moving Capabilities and STRICT to a neutral module with the setting key unchanged preserves behaviour, and no held file is involved.
- **Impact**: Plugins' frame authority is configured by a setting named for lavish and changes when lavish's adapter or capability code changes; removing or reshaping lavish breaks plugins.
- **Refactor direction**: Move Capabilities<G> (with its TTL/cap) and the STRICT AsciiSet to a shared module (e.g. crate::capability / crate::web::encode) that lavish and plugins both import; keep the setting key unchanged.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: fixed

### `r3-arch-orch-5` — Leaky ownership: merge_slot rows written outside merge/slots, the module that owns the slot row

- **Category**: Architecture coherence
- **Pattern**: Leaky ownership: merge_slot rows written outside merge/slots, the module that owns the slot row
- **Location**: crates/overlord/src/merge/ci.rs:174-181 (record_override); merge/repo_moves.rs:71-84,141 (UPDATE OR IGNORE merge_slot SET repo / UPDATE merge_slot SET repo); merge/callable.rs:355 (state='called' literal)
- **Evidence**: merge/slots/{rows,transitions,settle}.rs own the slot row and its state machine (round 2 r2-arch-orch-1 moved train writes there). merge/ci.rs:176 still runs `UPDATE merge_slot SET ci_override_head=head_sha, ci_override_checks=?1` directly, and merge/ci.rs:121 reads those columns. merge/repo_moves.rs rewrites merge_slot.repo with raw SQL at l.78 and l.141. merge/callable.rs:355 matches `state='called'` as a raw literal instead of using the slot module's state constants or query helpers.
- **Verification**: merge/repo_moves.rs:78,141 write merge_slot.repo with raw SQL. merge/callable.rs:355 matches state='called' as a literal, although slots/rows.rs:404 defines CALLED. The ci.rs:121,176 part of the finding sits in a file held by ci-own-runners. The pattern is also widespread: off-limits merge/land.rs uses state='called' at least 8 times, and slots/calls.rs uses it too. So the finding's sharpest form is overstated, and a complete fix needs off-limits files. Only the repo_moves.rs and callable.rs parts are safely fixable now.
- **Impact**: Slot columns and states are written from 3 extra files, so a change to the slot row (a renamed column, a new state, an updated_ts rule) must be found by grep across merge/ instead of in slots/rows.rs.
- **Refactor direction**: Add slot-row helpers in merge/slots/rows.rs (set_ci_override, set_repo) and a query helper for 'a called slot on repo/base', and call them from ci.rs, repo_moves.rs and callable.rs. Keep the SQL identical, so behaviour does not change.
- **Severity & priority**: Low · priority 20 · confidence 0.8
- **Status**: deferred: ci-own-runners

### `r3-clarity-daemon-1` — Inconsistent terminology: merge-call TTL constants named 'ticket'

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: merge-call TTL constants named 'ticket'
- **Location**: crates/overlord/src/config/stored.rs: TICKET_TTL_SETTING (167), TICKET_TTL_MINUTES/MIN/MAX (293-295); spec at 1100-1117
- **Evidence**: TICKET_TTL_SETTING = "merge.ticket-ttl-minutes" is, by its own doc (165-166) and spec label (1103 'Minutes a land may go without progress'), the TTL of a called merge slot; merge/slots/transitions.rs:14 reads it as ttl_minutes 'The minutes a call lasts'. Everywhere else 'ticket' is the work item (DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING three lines below is a real ticket setting, TICKET_NUDGE_SETTING at 317, STALL_HELD 'held ticket' at 314).
- **Verification**: TICKET_TTL_SETTING (crates/overlord/src/config/stored.rs:165-167) is documented as the TTL of overlord's land of a called slot, and merge/slots/transitions.rs:15 reads it as the call TTL, so the 'ticket' name misleads. A naming issue in one family of constants is friction, so low, not medium. The defect is rooted in config/stored.rs, which held3.tsv lists as off-limits (ci-own-runners, server-chrome-live-view); config/settings.rs and cli/merge.rs:22 are also held, so the rename cannot be made now.
- **Impact**: A reader seeing TICKET_TTL_* next to ticket-lifecycle settings assumes it bounds a ticket's life, not a merge call; grepping 'call ttl' misses it.
- **Refactor direction**: Rename the Rust constants to CALL_TTL_SETTING / CALL_TTL_MINUTES / CALL_TTL_MIN / CALL_TTL_MAX (stored key string unchanged) and update importers config/settings.rs, merge/slots/transitions.rs; cli/merge.rs:22 import is in an off-limits file (github-app-overlordd) and follows when freed.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: deferred: server-chrome-live-view, ci-own-runners

### `r3-clarity-orch-4` — Magic strings: single merge_slot state literals in SQL beside SlotState::as_str

- **Category**: Code clarity
- **Pattern**: Magic strings: single merge_slot state literals in SQL beside SlotState::as_str
- **Location**: crates/overlord/src/merge/slots/calls.rs:78,369; merge/slots/queries.rs:17,41,98,108,234; merge/slots/rows.rs:362; merge/slots/settle.rs:183; merge/slots/transitions.rs:233,354; merge/callable.rs:355
- **Evidence**: Round 1 named the live-state set (SlotState::LIVE_SQL), and round 2 bound TrainState values via as_str. The slot queries still write individual states as literals 12 times: state='called' (calls.rs:78,369, callable.rs:355), state='merged' (queries.rs:17,41,98,108,234, rows.rs:362) and state='preparing' (settle.rs:183, transitions.rs:233,354). In record_call (calls.rs:78), the UPDATE writes 'called' as a literal, while the Slot it returns sets SlotState::Called (91), so the stored value and the in-memory value are spelled separately.
- **Verification**: Single-state SQL literals sit beside SlotState::as_str: calls.rs:78 writes state='called' while record_call returns SlotState::Called (line 91); calls.rs:369 and queries.rs:17, 41, 98, 108, 234 and rows.rs:362 use 'merged' and 'called' literals; settle.rs:183 and transitions.rs:233, 354 use 'preparing'. The merge/slots/ files are not on held3.tsv. The callable.rs:355 reference was not checked. The change is behaviour-preserving parameter binding.
- **Impact**: The slot state vocabulary is partly typed and partly literal, against the convention the two earlier rounds set for slots and trains. A rename or typo in one SQL string compiles and silently stops matching.
- **Refactor direction**: Bind SlotState::X.as_str() as a parameter in each statement, mirroring the TrainState fix, or add SlotState::MERGED_SQL-style constants for the predicates spliced into macros (queries.rs). Behaviour unchanged.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: partly fixed: the predicates spliced into concat! macros (queries.rs settled_slot_sql!, link_merged_by_slot_sql!, ticket fragments) keep their 'merged'/'cancelled' literals: concat! takes literals only

### `r3-complex-api-7` — Long functions with nested async/lock blocks

- **Category**: Appropriate complexity
- **Pattern**: Long functions with nested async/lock blocks
- **Location**: crates/overlord/src/rpc/supervisor/hibernate.rs: hibernate (l.184-303); rpc/supervisor/mod.rs: load_stored (l.540-633), watch (l.1296-1402); rpc/supervisor/child.rs: handshake_steps (l.561-641), exited (l.1040-1113)
- **Evidence**: hibernate 120 lines/22 decisions/nesting 4 (get_state, settle check, lock-and-check nap, stop, record in one fn); load_stored 94 lines nesting 4; watch 107 lines/19 decisions; exited 74 lines.
- **Verification**: hibernate at rpc/supervisor/hibernate.rs:184-303 (~120 lines) and watch at rpc/supervisor/mod.rs:1296-1402 (~107 lines) are long. However, their under-lock checks are already short scoped blocks with commented early exits (e.g. hibernate.rs:202-224, mod.rs:1306-1327), so the state-machine steps are readable. Extracting the under-lock decisions into sync helpers that return an enum is feasible but brings little gain, so this is low.
- **Impact**: Check-then-act under lock sequences are hard to verify; each is a state machine step with several early exits.
- **Refactor direction**: Extract the under-lock checks (nap_candidate, pending_stored) as sync helpers returning a decision enum, leaving the async function to act on it.
- **Severity & priority**: Low · priority 20 · confidence 0.65
- **Status**: partly fixed: mod.rs `load_stored`/`watch` and child.rs `handshake_steps`/`exited` left

### `r3-complex-api-9` — Deep nesting / branchy transcript mapping

- **Category**: Appropriate complexity
- **Pattern**: Deep nesting / branchy transcript mapping
- **Location**: crates/overlord/src/api/transcript.rs: entries_of (l.817-895), assistant_entries (l.724-778); api/session_tree.rs: drawn_tree (l.263-333); api/system_prompt.rs: omp_labels (l.283-356)
- **Evidence**: entries_of nesting 5, 15 decisions, inline closures (field, base) inside the custom_message arm; drawn_tree 71 lines/20 decisions/nesting 4; omp_labels 17 decisions.
- **Verification**: transcript.rs:817-895 entries_of holds the custom_message arm with inline closures field/base (l.829-841) and nested matches on customType. Splitting out a custom_message_entries function is a safe, local refactor, but the closures capture details, ts, read and key, so module-level helpers would need those as parameters. session_tree.rs:263 drawn_tree is a deliberate, documented stack-based algorithm (no recursion for deep chains) and is weak evidence of a defect.
- **Impact**: Message-kind arms inline their own helpers so none can be tested alone.
- **Refactor direction**: One function per entry type (custom_message_entries, ...) and move the local closures to module-level helpers.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: fixed (entries_of, omp_labels); drawn_tree partly

### `r3-complex-daemon-2` — Very long function that is a flat accumulation of ~120 `rows.push`/insert statements with positional inserts

- **Category**: Appropriate complexity
- **Pattern**: Very long function that is a flat accumulation of ~120 `rows.push`/insert statements with positional inserts
- **Location**: crates/overlord/src/config/settings.rs settings (lines 230-402)
- **Evidence**: 173 lines, 13 `?`-fallible row builders per screenful, positional `rows.insert(models, ...)` three times in a row (order is inverted: NODE_URL inserted first so URL ends up first), and `rows.iter().position(...)` lookups for 'after workspace.name' / 'Models section'. Ordering is expressed by statement order and insertion indices rather than data; several for-loops over id arrays are interleaved with single pushes and section comments.
- **Verification**: settings() (crates/overlord/src/config/settings.rs:230-402) builds rows by statement order, position() lookups and three inserts at the same index (l.250-254). The insert order is intentional and commented, and the code is linear pushes with low branching rather than complex control flow, so medium is overstated. The file is held by server-chrome-live-view.
- **Impact**: Adding or moving a setting requires understanding index arithmetic and statement order; the reversed triple insert is easy to break. The function mixes row construction, ordering and a final `direct` pass.
- **Refactor direction**: Describe the layout as an ordered table (`[Entry::Stored(id) | Entry::Daemon(id) | Entry::Slot(..) | Entry::Fn(..)]`) per section, build rows by one loop, and drop the insert-by-index calls by placing the three Mimic rows and the user-name row in the table where they belong.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: deferred: server-chrome-live-view

### `r3-complex-daemon-5` — Long procedural installer with nested early-exit and 12 distinct error constructions

- **Category**: Appropriate complexity
- **Pattern**: Long procedural installer with nested early-exit and 12 distinct error constructions
- **Location**: crates/overlord/src/doctor/fix.rs install_npm (108-202), also install_app (315-386), install_binary (240-310)
- **Evidence**: install_npm: 95 lines, 25 branch points (`?`/ok_or_else/map_err), 4 parameters, a 55-line `if fresh {}` block containing tempdir, two file writes, npm ci Call builder, JSON re-read, version check, bin check, chmod, rename; each step maps its own io error with a different label string. install_app (72) and install_binary (66) repeat the stage/verify/chmod/rename/swap_link skeleton.
- **Verification**: install_npm (crates/overlord/src/doctor/fix.rs:108-202) and install_binary (l.240-310) repeat the same skeleton: a fresh check, a tempdir under tools/, rename into tools/<name>-<version>, create bin/, swap_link, and the same installed/linked message. install_app (l.315-386) follows a different flow (pgrep, move the old bundle aside), so the 'three copies' claim is overstated. The file is held by github-app-overlordd.
- **Impact**: Three installers share a stage-verify-publish skeleton hand-copied; a fix to atomic publish (e.g. cleanup on failure) must be made in three bodies.
- **Refactor direction**: Extract `stage_npm(pin,env,exec,manifest,lock,tools)->Result<TempDir>` and `verify_installed(work,pin)`, and a shared `publish(work,dir,bin_dir,name,link)` used by all three installers; install_npm becomes validate -> (stage if fresh) -> publish.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: deferred: github-app-overlordd

### `r3-complex-daemon-7` — Large process-spawning function with inline stdin protocol, two nested async timeouts and a boxed future

- **Category**: Appropriate complexity
- **Pattern**: Large process-spawning function with inline stdin protocol, two nested async timeouts and a boxed future
- **Location**: crates/overlord/src/mcp_auth/omp_mcp.rs start_login (378-473)
- **Evidence**: 96 lines, 16 branch points, 3 nesting levels: tokio::time::timeout(async { while let ... { match login_frame } }) followed by a `Box::pin(async move { timeout(async { while let ... match }) ... })` that moves dir, stdin, child; 9 distinct `Error::internal(format!(..))` sites; command construction (12 chained builder calls) is inline.
- **Verification**: start_login (crates/overlord/src/mcp_auth/omp_mcp.rs:378-473) does command construction, spawn, the stdin frame, a timeout loop over login_frame (l.421-439) and a second boxed timeout loop (l.442-462) in one function. The second loop has different error semantics, returning LoginEnd::Failed instead of Error, so the duplication is structural only. Splitting it into spawn, await-URL and await-end helpers would keep behaviour and error text unchanged.
- **Impact**: Process setup, handshake and end-of-login waiting are one unit; the second timeout loop duplicates the first's `while next_line / match login_frame` structure with different return types.
- **Refactor direction**: Extract `spawn_login_child(env,name,dir)->Result<(Child,ChildStdin,Lines)>`, `await_authorization_url(&mut lines,name)->Result<String>` and `await_login_end(lines,name)->LoginEnd`; start_login composes them.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: fixed

### `r3-complex-daemon-8` — Function threading a mutable state through repeated early-return blocks

- **Category**: Appropriate complexity
- **Pattern**: Function threading a mutable state through repeated early-return blocks
- **Location**: crates/overlord/src/ci_main/pass.rs ci_main (467-560)
- **Evidence**: 94 lines, ~21 branch points: three early `return Ok(CiOutcome::..)` blocks each repeating `state.set_..; state.save(deps.state_file)?`, a 6-arm `match decide(..)` whose Restart arm builds a 5-field Restarted inline and a guard `if run.run_id != 0` that makes Restart appear twice (second arm or-pattern with Fail), so the match arms are not exhaustive in intent; stale-notice text is a 10-line format! inline.
- **Verification**: ci_main/pass.rs:467-560 repeats set_*+state.save+return in three early exits and has Restart(run) if run_id!=0 plus Restart(run)|Fail(run), so Restart is matched twice; stale notice is an inline format!. File is held by github-app-overlordd #164, so deferred.
- **Impact**: The 'save state then return' tail is hand-repeated; a new early exit that forgets save loses state. Restart(run) matching twice with a guard is easy to misread.
- **Refactor direction**: Extract `stale_notice(commit,minutes)->String`, make `Decision::Restart` carry only restartable runs (move the run_id!=0 check into `decide`), and wrap the exit paths in `fn finish(state,deps,outcome)->Result<CiOutcome>` that always saves.
- **Severity & priority**: Low · priority 20 · confidence 0.8
- **Status**: deferred: github-app-overlordd

### `r3-complex-orch-2` — Parameter list with data clumps (7 params, parallel Placed/Prepared structs)

- **Category**: Appropriate complexity
- **Pattern**: Parameter list with data clumps (7 params, parallel Placed/Prepared structs)
- **Location**: crates/overlord/src/swarm/dispatch.rs: dispatch_assigned (307-377), dispatch_to, start, struct Placed, struct Prepared
- **Evidence**: dispatch_assigned takes 7 params (s, exec, key, d, repo, todos, handoff), is 71 lines with 14 branches (worktree creation, replica path, spawn-or-reuse match with nested error discard, scratch fallback, retire on failure). todos/handoff then travel through Placed -> Prepared -> start as the same fields re-copied in three structs; dispatch_to, start and dispatch_assigned each re-take s, exec, key, d.
- **Verification**: dispatch_assigned (dispatch.rs 307-377) takes 7 params and ~14 branches; todos/handoff/worktree are copied Placed -> Prepared and (s, exec, key, d) is re-taken by dispatch_to and start. The duplication is only three or four fields and Prepared adds derived pane/notice/head, so it is friction rather than medium maintenance cost. Extracting the spawn-or-reuse match and bundling a context is feasible without behaviour change.
- **Impact**: Each layer re-lists the same fields; adding one dispatch input touches 3 structs and 3 signatures.
- **Refactor direction**: Bundle (s, exec, key, d) into one `DispatchCtx<'_>` carried by all layers and fold todos/handoff into it; extract `session_for(...)` (the `d.to`/spawn match with the discard-on-error arm) from dispatch_assigned.
- **Severity & priority**: Low · priority 20 · confidence 0.7
- **Status**: fixed

### `r3-complex-rustlib-9` — Long function building a layered document with repeated placement logic

- **Category**: Appropriate complexity
- **Pattern**: Long function building a layered document with repeated placement logic
- **Location**: crates/overlord-core/src/prompt_layer.rs: apply (212-283)
- **Evidence**: 72 lines, cc≈13, depth 4; two loops (shipped rules, workspace rules) each build a `Rule` + `Placed` with parallel `row.and_then(|r| r.text.clone()).unwrap_or_else(..)` patterns and then repeat the same `match place { Shipped => seq.push, other => pending.push }` split.
- **Verification**: prompt_layer.rs:212-283 does construct a Rule and Placed in two loops and repeats the `Shipped => seq.push / other => pending.push` split (:240-243 and :265-268). The evidence overstates the parallelism: only the shipped loop uses `row.and_then(..).unwrap_or_else` overrides, while the own-rule loop has different semantics (body is required, examples and when have no shipped fallback, the place comes from base_after), so the two blocks are not near-identical. Extracting an `enqueue(seq, pending, place, id, placed)` helper is a safe, behaviour-preserving small win, and a new Rule field would indeed need adding in both constructors.
- **Impact**: Two near-identical rule-construction/placement blocks; a new rule field must be added in both.
- **Refactor direction**: Extract `shipped_rule(s, row) -> Placed` and `own_rule(row) -> Option<Placed>` plus `fn enqueue(seq,pending,place,id,placed)`.
- **Severity & priority**: Low · priority 20 · confidence 0.65
- **Status**: fixed

### `r3-complex-web-3` — Long component, many branches

- **Category**: Appropriate complexity
- **Pattern**: Long component, many branches
- **Location**: web/src/features/settings/roles/RoleStack.tsx:68-228 StackRow
- **Evidence**: ~160 lines, ~20 decision points, local fork/set handlers inside the component, nested ternary JSX
- **Verification**: StackRow spans web/src/features/settings/roles/RoleStack.tsx:68-228, but most length is JSX markup; the fork handler is already a 3-line closure delegating to flow.start/forkWords (RoleStack.tsx:103-108), so the suggested pure forkOf helper adds little. Splitting header/actions subcomponents is feasible; severity is low, not medium.
- **Impact**: Mixes stack-entry rendering, fork logic and state-dependent controls
- **Refactor direction**: Split into StackRowHeader, StackRowActions and a pure forkOf(entry) helper
- **Severity & priority**: Low · priority 20 · confidence 0.6
- **Status**: fixed

### `r3-complex-web-4` — Very long dialog component

- **Category**: Appropriate complexity
- **Pattern**: Very long dialog component
- **Location**: web/src/features/settings/McpServers.tsx:311-499 AddServerDialog
- **Evidence**: ~188 lines in one function, 2 stateful hooks, nested set/updater closures, form fields for several transport kinds rendered inline
- **Verification**: AddServerDialog at web/src/features/settings/McpServers.tsx:311-499 is long, but it handles only two transports (stdio vs http, toggled by `stdio` at ~328) with a shallow set() patch helper; length is mostly repetitive Field/Input markup. Extracting StdioFields/HttpFields components is safe, but the maintenance cost is low rather than medium.
- **Impact**: Per-transport form variants live in one body; adding a transport edits the whole function
- **Refactor direction**: One field-group component per transport kind, with the draft reducer outside the dialog
- **Severity & priority**: Low · priority 20 · confidence 0.6
- **Status**: fixed

### `r3-complex-web-6` — Large page component aggregating many concerns

- **Category**: Appropriate complexity
- **Pattern**: Large page component aggregating many concerns
- **Location**: web/src/features/memory/MemoryPage.tsx:312-490 MemoryPage
- **Evidence**: ~178 lines, 2 hooks plus useMemoryPage/useNow, 13 decision points, 6 props with inline object type, unavailable state, search form, chip filters and list all inline
- **Verification**: MemoryPage at web/src/features/memory/MemoryPage.tsx:312-487 holds the unavailable-backend branch (`unavailable` at ~334), search form and list in one return tree, though the list is already extracted (MemoryList at :488) and FilterChips at :220. Extracting MemoryUnavailable/MemorySearchForm is a safe low-value cleanup.
- **Impact**: Unavailable-backend empty state, search form and results share one return tree
- **Refactor direction**: Extract MemoryUnavailable and MemorySearchForm components
- **Severity & priority**: Low · priority 20 · confidence 0.65
- **Status**: fixed

### `r3-dead-orch-4` — Constant-valued parameter: `sender: Option<&str>` is None at every call site

- **Category**: Dead code
- **Pattern**: Constant-valued parameter: `sender: Option<&str>` is None at every call site
- **Location**: crates/overlord/src/merge/slots/notices.rs tell_slots_moved (l.73-78, forwarded at l.92)
- **Evidence**: `rg -n -w tell_slots_moved crates` finds two callers: swarm/reassign.rs:183 `tell_slots_moved(&s.db, s.notify.as_ref(), &moved, None)` and cli/subject.rs:312-317, whose fourth argument is `None`. No test calls it. The parameter is only forwarded to tell_orchestrator, where other callers do supply a sender, and the doc comment 'Tell the orchestrator, from `sender`, …' describes a choice no caller makes.
- **Verification**: tell_slots_moved (merge/slots/notices.rs:73-78) has two callers, swarm/reassign.rs:183 and cli/subject.rs:312-317, both passing None for sender, which is then forwarded to tell_orchestrator at l.92. The parameter is effectively constant. But cli/subject.rs is listed in held3.tsv for github-app-overlordd, so the signature change cannot be made now without touching an off-limits file; defer it to that ticket.
- **Impact**: Each caller has to spell out a None, and readers may think some path sends a slot-moved notice as a named session.
- **Refactor direction**: Drop the parameter from tell_slots_moved, pass `None` to tell_orchestrator inside it, update the two callers and reword the doc line. Behaviour is unchanged.
- **Severity & priority**: Low · priority 20 · confidence 0.9
- **Status**: deferred: github-app-overlordd

### `r3-design-daemon-4` — Duplicated logic (DRY): two capability-URL frame proxies re-implement the same response helpers

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): two capability-URL frame proxies re-implement the same response helpers
- **Location**: crates/overlord/src/lavish/proxy.rs:31-48 status, apply, 202 kit; crates/overlord/src/plugins/frame.rs:74-78 status, 157-173 apply, 211 kit
- **Evidence**: The `fn status(code: StatusCode) -> Response { let mut response = Response::new(Body::empty()); *response.status_mut() = code; response }` body is the same in both files, found by an AST body match. Both router() functions are built the same way: the route `/<x>/v/{cap}/{*rest}` with get(serve), a method_not_allowed_fallback that answers 404, and with_state(deps). Both files also define `apply(response, headers)`, which inserts each header from a list of (&static str, String) pairs and skips values that are not valid header values (proxy.rs:38 takes a Vec, frame.rs:157 a slice), and both define an async `kit(deps, file)` that serves the plugin-kit asset. Both cap size at 32 MiB (MAX_PAGE and MAX_FILE). plugins/frame.rs already imports lavish::adapter::STRICT and reuses lavish::capability.
- **Verification**: lavish/proxy.rs:31-35 and plugins/frame.rs:74-78 have the identical status() body; apply() duplicates at proxy.rs:38 (Vec) and frame.rs:157 (slice); both routers use the same fallback-404 shape. Trivial, behaviour-preserving to share one helper; neither file is off-limits.
- **Impact**: Small, but these are two parallel proxies for sandboxed frames, so a change to how a bare status is answered, such as adding no-store headers, has to be made twice.
- **Refactor direction**: Use axum's `StatusCode::into_response()`, or put one shared helper in a common http module and call it from both routers.
- **Severity & priority**: Low · priority 20 · confidence 0.9
- **Status**: fixed

### `r3-design-rustlib-4` — Duplicated logic (DRY): find -exec/-execdir/-ok/-okdir body extraction written twice

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): find -exec/-execdir/-ok/-okdir body extraction written twice
- **Location**: crates/overlord-core/src/clean.rs::transform_in_find (l.410-427); crates/overlord-core/src/guard/rules/dispatch.rs::find_exec (l.991-1010)
- **Evidence**: Both scan args for `-exec|-execdir|-ok|-okdir`, take the words up to the next `;` or `+`, and recurse into them (clean: transform_in_words; guard: dispatch). Same option list literal and same terminator set in two files; clean.rs already imports guard::rules::programs::{SHELLS, unwrap} for the same reason.
- **Verification**: clean.rs:410-427 transform_in_find and guard/rules/dispatch.rs:991-1010 find_exec both scan for -exec/-execdir/-ok/-okdir and take words up to ; or +, duplicating the option list and terminator set. Both files are free, and a shared pub(crate) helper can replace both bodies without changing output.
- **Impact**: A new find action (e.g. a new terminator form) must be added in both walkers; the shell walker in clean.rs already drifted from the guard once (r2-design-rustlib-1).
- **Refactor direction**: Add a pub(crate) `find_exec_bodies(args) -> impl Iterator<Item=&[String]>` next to programs::unwrap and have both transform_in_find and find_exec iterate it.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: fixed

### `r3-react-tooling-2` — Rule 5 (type escape hatch): an unchecked `as V` cast from the Base UI radio value into the caller's union, which survived round 2's fix of the same pattern (r2-react-tooling-3)

- **Category**: react-tooling
- **Pattern**: Rule 5 (type escape hatch): an unchecked `as V` cast from the Base UI radio value into the caller's union, which survived round 2's fix of the same pattern (r2-react-tooling-3)
- **Location**: web/src/features/reading/ReadingSection.tsx: the generic choice row's RadioGroup `onValueChange={(next) => onChange(next as V)}` (l.132)
- **Evidence**: Round 2 replaced seven `onValueChange` casts into domain unions (Pinned, MemoryPage, SessionPromptTab, ScheduleBuilder, ScheduleEditor, RolesPane) and marked them fixed. The generic row in ReadingSection still asserts `next as V`, where `V` is the setting's literal union (`options: readonly Option<V>[]`, `value: V`), and it does not check that `next` is one of `options`' values. Every Reading setting rendered through this row (ReadingSection.tsx:157 onward) passes through the cast.
- **Verification**: `onValueChange={(next) => onChange(next as V)}` is still at web/src/features/reading/ReadingSection.tsx:132, while sibling sites narrow with isOneOf/find (Pinned.tsx:206, SessionPromptTab.tsx:108, MarketplaceToken.tsx:46), so the convention is inconsistent. The stated drift risk is overstated: the Radio.Root items are generated from the same `options` (ReadingSection.tsx:136-145), so `next` can only be an option value; this is a type-escape-hatch tidy-up, not a bug. Narrowing via `options.find` keeps identical behaviour for all reachable values.
- **Impact**: If the radio items and `options` drift (a removed option, or a value the Radio items carry that the type does not), the value is stored as a valid `V` in the Reading store (localStorage, reading.ts) without any check. This is the same check round 2 added elsewhere, so the codebase now has two conventions for the same boundary.
- **Refactor direction**: Narrow against the options the row already holds: `onValueChange={(next) => { const hit = options.find((o) => o.value === next); if (hit) onChange(hit.value); }}`, or use the shared membership guard that round 2 introduced for the other call sites. Valid values behave the same, and an unknown value is ignored rather than stored.
- **Severity & priority**: Low · priority 20 · confidence 0.6
- **Status**: fixed

### `r3-state-api-2` — Long-lived runtime caches stored in the test-seam struct; three conventions for per-app lazily built state

- **Category**: State management
- **Pattern**: Long-lived runtime caches stored in the test-seam struct; three conventions for per-app lazily built state
- **Location**: crates/overlord/src/api/mod.rs: Seams (l.76-88, documented 'Each route group's test doubles' at l.134-135); crates/overlord/src/api/routes/reads.rs: ReadsSeams.status / .conversations (l.36-42), status_reader (l.66-71), conversation_id (l.193-225); crates/overlord/src/api/routes/titles.rs: TitlesSeams.titler (l.28-31), titler (l.37-43); crates/overlord/src/api/routes/stream.rs: Hub (l.28-41); crates/overlord/src/api/routes/panel.rs: Processes (l.364-368, l.373)
- **Evidence**: ApiDeps.seams is documented as test doubles, yet ReadsSeams holds the production StatusReader cache (Arc<OnceLock<StatusReader>>) and the per-session conversation-id cache (Arc<Mutex<HashMap<String, Conversation>>>). TitlesSeams holds the production Titler in a pub Arc<OnceLock<Titler>>, so a test can pre-set or share it. The same kind of state, built once per app from ApiDeps, lives in two more places: stream's Hub and panel's Processes sit in axum Extension layers added in router() (stream.rs:40, panel.rs:373), while McpProbes, McpLogins, Terminals and Lavish are plain ApiDeps fields (mod.rs:128-147). Because Seams derives Clone and shares these Arcs, every clone of the seams shares the caches.
- **Verification**: ReadsSeams holds the production StatusReader OnceLock and the conversations map (api/routes/reads.rs:39-42, 66-71), and TitlesSeams exposes a pub Arc<OnceLock<Titler>> (titles.rs:28-31). The placement is deliberate and documented ('and the reader they build once per app', reads.rs:34-35; titles.rs:24-25), so this is an inconsistency of convention rather than mixed concerns, and low severity. Moving the caches into ApiDeps means editing api/mod.rs (Seams and ApiDeps), which server-chrome-live-view holds.
- **Impact**: The mutable state behind each route has to be found in three places. A test that builds its seams by cloning another's shares that test's caches without saying so. Code reading `deps.seams` for a mock silently mutates production caches (conversation_id inserts into seams.reads.conversations, reads.rs:203-225).
- **Refactor direction**: Keep Seams to injectable doubles only (mimic, model, exec, fetch_catalog, …). Move the runtime caches (status reader, conversations, titler, change hub, processes state) into ApiDeps fields built in ApiDeps::new from those seams, the convention already used for mcp_probes, terminals and lavish. Their routes then read deps.<cache> and the Extension layers disappear.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: deferred: server-chrome-live-view

### `r3-complex-orch-3` — Long function with deep early-return nesting

- **Category**: Appropriate complexity
- **Pattern**: Long function with deep early-return nesting
- **Location**: crates/overlord/src/swarm/rebrief.rs: deliver_brief (266-346)
- **Evidence**: 82 lines, 5 parameters, 11 branches; a nested `match &target.pane { Some(pane) if ... => match s.host.status(pane).await { Err(e) => { log; if brief_notice(..)? .is_some() { push } return } } }` reaches 5 levels; the 'push session to pending if notice is owed' idiom (`if brief_notice(..)?.is_some() { out.pending.push(target.session) }`) is written three times, and the same Notice-tell-failed path is a fourth.
- **Verification**: deliver_brief (rebrief.rs 266-346) is ~80 lines, ~11 branches (below the CC>15 medium bar) with nesting up to 4-5. Evidence is slightly overstated: the `brief_notice(..)?.is_some() -> pending.push` idiom appears twice (pane-unread arm, !start_shells arm); the other pushes (!tell_now, tell failure) are unconditional because the notice is already in hand. Splitting the agent-running and shell branches is safe.
- **Impact**: Three delivery outcomes (pane unread, agent running, plain shell) are interleaved with the same owed-notice bookkeeping, so each can only be changed by reading the whole function.
- **Refactor direction**: Extract `owe_notice(s, key, &target, out)` for the repeated pending push, `pane_status(...) -> Result<Option<PaneStatus>>` for the first match, and split the agent-running branch from the shell branch into `tell_running_agent` / `start_in_shell`.
- **Severity & priority**: Low · priority 18 · confidence 0.7
- **Status**: fixed

### `r3-complex-orch-4` — High parameter count suppressed by allow(too_many_arguments)

- **Category**: Appropriate complexity
- **Pattern**: High parameter count suppressed by allow(too_many_arguments)
- **Location**: crates/overlord/src/swarm/sessions_life.rs: launch_main (223-)
- **Evidence**: 8 parameters (s, key, cwd, main_session, model, label, name, restore) under #[allow(clippy::too_many_arguments)] with no reason; four of them are optional strs of the same type (`label`, `name`, `restore`, plus `model`), easy to transpose. The body already builds `WorkspaceFields` and `Starting` from them, so those structs exist as the natural carrier.
- **Verification**: launch_main (sessions_life.rs 223-233) has 8 params under a bare #[allow(clippy::too_many_arguments)] with no reason; three are Option<&str> (label, name, restore) next to model: &str, so transposition compiles. Callers are restart.rs:153, :294 and sessions_life.rs:310, none held; a MainLaunch struct is a mechanical, behaviour-preserving change.
- **Impact**: Callers (`create`, `restart`) pass positional Option<&str> values; a swapped `name`/`label` compiles.
- **Refactor direction**: Pass a `MainLaunch<'_> { cwd, session, model, label, name, restore }` struct (the neighbouring struct above it with `size, model, name, repo` shows the pattern).
- **Severity & priority**: Low · priority 18 · confidence 0.85
- **Status**: fixed

### `r3-design-rustlib-6` — Duplicated logic (DRY): JS whitespace set encoded twice, the regex form owned by the redaction module

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): JS whitespace set encoded twice, the regex form owned by the redaction module
- **Location**: crates/overlord-core/src/json.rs::is_js_space (l.68-81); crates/overlord-core/src/redact.rs::SPACE (l.18-20); importers guard/rules/{channels,code,context,launchers}.rs
- **Evidence**: json.rs:69 lists the JS \s code points as a char match (\t \n \x0B \x0C \r space \xA0 \u1680 \u2000-\u200A \u2028 \u2029 \u202F \u205F \u3000 \uFEFF); redact.rs:19 lists the same set again as a regex character class. Four guard rule modules import `crate::redact::SPACE` purely for whitespace, and code.rs imports both forms (l.14-15).
- **Verification**: json.rs:69-81 is_js_space and redact.rs:19 SPACE each encode the JS \s set, one as a char match and one as a regex class. Four guard rule modules (channels.rs:11, context.rs:23, launchers.rs:10, code.rs:15) import crate::redact::SPACE only for whitespace. json.rs, redact.rs and the rules are all free, so consolidation needs no behaviour change.
- **Impact**: Two hand-kept copies of one set; guard rules depend on the redaction module for a lexical constant unrelated to redaction.
- **Refactor direction**: Move SPACE into json.rs beside is_js_space (one place for JS lexical classes) with a test asserting both agree over the code points, and update the importers.
- **Severity & priority**: Low · priority 18 · confidence 0.85
- **Status**: fixed

### `r3-arch-orch-2` — Compatibility re-export alias: a merge::slots function re-exported from store under a second name

- **Category**: Architecture coherence
- **Pattern**: Compatibility re-export alias: a merge::slots function re-exported from store under a second name
- **Location**: crates/overlord/src/store/task_links.rs:246-247 (pub use crate::merge::slots::prs_of_ticket as merge_slot_prs); consumer swarm/pr_facts.rs:192
- **Evidence**: `// swarm::pr_facts reads the slots' pull requests under this name.` followed by `pub use crate::merge::slots::prs_of_ticket as merge_slot_prs;`. Its only user is swarm/pr_facts.rs:192 (task_links::merge_slot_prs). One function now has two names in two modules, and store re-exports a merge item. This mirrors the round-2 shim r2-arch-orch-4 (merge::slots re-exporting store ticket lookups under slug_of_ticket), in the opposite direction.
- **Verification**: store/task_links.rs:247 is `pub use crate::merge::slots::prs_of_ticket as merge_slot_prs`, and its consumer is swarm/pr_facts.rs:192. The fix edits swarm/pr_facts.rs, which held3.tsv lists for github-app-overlordd, so the finding is deferred.
- **Impact**: Readers of pr_facts think the merge-slot PR set is a task_links query owned by store. A grep for prs_of_ticket misses the call site, and the alias adds one more store->merge edge (see the layer-inversion finding).
- **Refactor direction**: Delete the alias and have swarm/pr_facts.rs call crate::merge::slots::prs_of_ticket directly.
- **Severity & priority**: Low · priority 15 · confidence 0.9
- **Status**: deferred: github-app-overlordd

### `r3-clarity-daemon-5` — Misleading doc: orphaned doc comment merged into another constant's rustdoc, plus cryptic numeric references

- **Category**: Code clarity
- **Pattern**: Misleading doc: orphaned doc comment merged into another constant's rustdoc, plus cryptic numeric references
- **Location**: crates/overlord/src/config/stored.rs:284-299
- **Evidence**: Lines 284-285 document 'The tickets a session may hold waiting behind its one running ticket ... (11's per-session queue)' but no item follows; the next doc line (286) and POOL_SIZE_DEFAULT (287) follow, so rustdoc for POOL_SIZE_DEFAULT starts with the queue text. The bare '(11)', '(12)', '(13)', '(14)', '(15)' at 285-299 and config/settings.rs:10 point to nothing in the code.
- **Verification**: stored.rs:284-285 describe a per-session queue with no item after them, so they merge into the rustdoc of POOL_SIZE_DEFAULT (stored.rs:286-287). Bare references such as (13), (14), (12) and (11) appear at stored.rs:286-296 and config/settings.rs:10 and resolve to nothing. Both files are off-limits.
- **Impact**: Hover/rustdoc on POOL_SIZE_DEFAULT describes a deleted setting; readers cannot resolve the numbered references.
- **Refactor direction**: Delete the orphaned two lines; replace the numbers with the name of what they cite or drop them.
- **Severity & priority**: Low · priority 15 · confidence 0.85
- **Status**: deferred: files held by other tickets during the scan

### `r3-clarity-orch-5` — Cryptic, role-encoding single-letter names for Session parameters; `s` reused for a ticket row where it means &Swarm everywhere else

- **Category**: Code clarity
- **Pattern**: Cryptic, role-encoding single-letter names for Session parameters; `s` reused for a ticket row where it means &Swarm everywhere else
- **Location**: crates/overlord/src/swarm/fallback.rs:332,368,432,492,595,635,694 (a: &Session); swarm/restore.rs:354,369,390,406,434,573 (a: &Session); swarm/rebrief.rs:110,365 (w: &Session), 211 (m: &Session), 162 (a: &Session); swarm/reconcile.rs held_stall (s: &Row) next to Ctx.s: &Swarm
- **Evidence**: rg finds 17 `<letter>: &Session` parameters in swarm/, with the session's role (agent / worker / main) encoded only in the letter: `a`, `w` and `m` are used for the same type, sometimes in the same file (rebrief.rs uses all three). Across swarm/, `s` is the &Swarm handle (Ctx.s in reconcile.rs; s: &Swarm in dispatch, alerts, idle, …), but reconcile.rs held_stall takes `s: &Row`, a ticket row. reconcile.rs also defines `struct Claim` (a held ticket's stall facts), while store/task_links.rs exports a different `Claim` (a PR the rule gives a ticket).
- **Verification**: swarm/fallback.rs (lines 332, 368, 432, 492, 595, 635, 694), restore.rs (354, 369, 390, 406, 434, 573) and rebrief.rs (110, 162, 211, 365) take single-letter &Session parameters. rebrief.rs uses w, a and m in the same file. reconcile.rs:384 declares held_stall(s: &Row, ...) next to Ctx.s: &Swarm, and reconcile.rs:396 declares a private struct Claim, while store/task_links.rs:47 exports a different Claim. None of these files are on held3.tsv. The fix is pure renames.
- **Impact**: Readers have to infer the role from one letter, and `s` changes meaning between functions in the same pass. The two Claim types mean different things.
- **Refactor direction**: Rename to `agent`, `worker` and `main_session`, and rename held_stall's parameter to `ticket`. Rename reconcile's private Claim to TicketVerdict or StallClaim. These are pure renames.
- **Severity & priority**: Low · priority 15 · confidence 0.85
- **Status**: fixed

### `r3-clarity-rustlib-5` — Inconsistent terminology: `Trace` and `Seen` for the same run record, and `seen` reused for an unrelated local (r2-clarity-rustlib-5, still present)

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: `Trace` and `Seen` for the same run record, and `seen` reused for an unrelated local (r2-clarity-rustlib-5, still present)
- **Location**: crates/overlord-core/src/guard/rules/context.rs:215 (Ctx::seen), 244-266 (struct Seen, from_trace, into_trace); guard/mod.rs:493-496, 536-548 (Seen::from_trace/into_trace), 562 (`let mut seen: Vec<(String, String)>`), 605
- **Evidence**: Seen's doc: 'A `Trace` as the contexts of one check share it'; it holds the trace's runs and policy and converts both ways. guard/mod.rs uses `seen` for this shared trace at 493/536 and, 15 lines later at 562, for an unrelated Vec<(String,String)>. Runs are written into it by `record`: trace, seen and record name one concept.
- **Verification**: Seen is documented as 'A `Trace` as the contexts of one check share it' (context.rs:244). guard/mod.rs uses `seen` for it at 493 and 536, then reuses `seen` for an unrelated Vec<(String,String)> at 562. guard/mod.rs is off-limits (guard-secret-scan-base) and imports Seen at line 35. Renaming the type or the field would require editing that file, so this should be deferred to guard-secret-scan-base.
- **Impact**: A reader looking for where runs are traced must learn that `seen` is the trace; the same identifier means two different things within guard/mod.rs.
- **Refactor direction**: Rename Seen to SharedTrace and the Ctx::seen field to shared_trace (avoids clashing with existing `trace` locals in guard/mod.rs).
- **Severity & priority**: Low · priority 15 · confidence 0.85
- **Status**: deferred: guard-secret-scan-base

### `r3-complex-daemon-11` — Long mechanical wiring function

- **Category**: Appropriate complexity
- **Pattern**: Long mechanical wiring function
- **Location**: crates/overlord/src/daemon/compose.rs parts (235-400)
- **Evidence**: 166 lines, 6 branch points, ~16 repeated `parts.passes.set(super::boot::PassName::X, Box::new(Y::new(Arc::clone(&exec))))` statements followed by loops/seeds registration.
- **Verification**: daemon/compose.rs:230-400 parts() is ~166 lines of repeated parts.passes.set(...) with an unused_mut/let_and_return allow. File not held; grouping into helpers is behaviour-preserving. Low impact.
- **Impact**: Low risk, but each new pass edits one 166-line body with positional dependencies on `exec` and `rt`; length is the only issue.
- **Refactor direction**: Group into `register_boot_passes(&mut passes, rt, &exec)`, `register_seeds(...)`, `register_loops(...)` by layer.
- **Severity & priority**: Low · priority 15 · confidence 0.75
- **Status**: fixed

### `r3-complex-web-7` — Long data-table hooks

- **Category**: Appropriate complexity
- **Pattern**: Long data-table hooks
- **Location**: web/src/features/table/useDataTable.tsx:151-283 useDataTable; :283-404 useTableModel
- **Evidence**: useDataTable ~132 lines with ~14 decision points; useTableModel ~121 lines with ~13; options object is a wide DataTableOptions<T> and the file totals 553 lines
- **Verification**: useDataTable (web/src/features/table/useDataTable.tsx:151-283) and useTableModel (:283-404) exist at the cited ranges, with useTableSelection already split at :404. Length is real but they are one concern (table state wiring) and splitting grouping/facets into hooks is optional friction reduction; low severity, safe.
- **Impact**: State wiring (URL, selection, grouping, facets) sits in two long functions in one file
- **Refactor direction**: Split per concern (useTableGrouping, useTableFacets) into files alongside useTableSelection
- **Severity & priority**: Low · priority 15 · confidence 0.55
- **Status**: declined: useDataTable/useTableModel share ~10 derived values (model, selection, grouping, facets); splitting threads them through new hook signatures for no behaviour gain, checker rated it optional/low.

### `r3-complex-web-9` — Long UI primitive with many branches

- **Category**: Appropriate complexity
- **Pattern**: Long UI primitive with many branches
- **Location**: web/src/components/ui/sidebar.tsx:321-434 SidebarRail (file 859 lines)
- **Evidence**: 113-line function, ~14 decision points; file is the second largest in web/src
- **Verification**: SidebarRail (components/ui/sidebar.tsx:321-434) is about 113 lines with roughly 12 decision points: a collapsed/mobile early return (:337) plus inline onKeyDown, onPointerDown/Move and onLostPointerCapture handlers (:360-428). The local drag logic is intentional and documented (:316-320), and it is readable as written. Moving the press/swallowClick refs and handlers into a useRailDrag hook would preserve behaviour; the payoff is small.
- **Impact**: Vendored-style shadcn primitive grown local logic
- **Refactor direction**: Extract rail drag/resize handlers into a hook
- **Severity & priority**: Low · priority 15 · confidence 0.65
- **Status**: fixed

### `r3-dead-daemon-2` — Production function used only by tests

- **Category**: Dead code and unused artifacts
- **Pattern**: Production function used only by tests
- **Location**: crates/overlord/src/pins.rs:1486-1497 end_due (and doc links at pins.rs:8, 376, 751, 1532; pins_pass.rs:1)
- **Evidence**: `pub fn end_due(db, key, now, reads)` only forwards to `end_due_with(db, key, now, reads, &TodoReads::new())`. The only production caller of the pair, pins_pass.rs:15/104, calls `end_due_with`. Outside doc comments, `rg -w end_due crates` finds only tests/pins.rs:10 and its uses. Still, the module docs (pins.rs:8, pins_pass.rs:1 'as [`crate::pins::end_due`] judges') name `end_due` as the function the boot pass runs.
- **Verification**: pins.rs:1490-1497 end_due only forwards to end_due_with with TodoReads::new(). Production calls end_due_with directly, and outside doc comments end_due appears only in src/tests/pins.rs. The documented entry point is a link at pins_pass.rs:1, and swarm/pins_pass.rs is held by github-app-overlordd. Removing or cfg(test)-gating end_due would break that intra-doc link, so the fix must wait for that ticket (deferred: github-app-overlordd).
- **Impact**: A reader following the docs lands on a wrapper that drops the to-do reads, which the real pass never uses. A change made there (or a bug reproduced with it) misses the to-do path production takes.
- **Refactor direction**: Remove `end_due` (or gate it `#[cfg(test)]` like the other test helpers in this slice, e.g. cron/scheduler.rs job_ids). Point the docs at `end_due_with` and have tests pass `&TodoReads::new()` explicitly.
- **Severity & priority**: Low · priority 15 · confidence 0.9
- **Status**: deferred: github-app-overlordd

### `r3-design-daemon-2` — Duplicated logic (DRY) with drift: u32-pid-to-process-group SIGKILL written three times, one with a safety check

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: u32-pid-to-process-group SIGKILL written three times, one with a safety check
- **Location**: crates/overlord/src/processes/host.rs:33-40 kill_group; crates/overlord/src/processes/runner.rs:280-288 kill_group; crates/overlord/src/terminal/orphans.rs:41-45 HostProcesses::kill_group (plus the `i32::try_from(pid).ok().and_then(Pid::from_raw)` conversion again at processes/host.rs:25,44, terminal/pty.rs:71, lavish/runtime.rs:153)
- **Evidence**: Three functions named kill_group convert a u32 pid to a rustix Pid and call kill_process_group(group, Signal::KILL), ignoring the result. Only processes/host.rs first checks `leads_group(pid)`, which refuses init, a pid that leads no group, and overlordd's own group. runner.rs and orphans.rs signal the group with no such check. The pid conversion idiom appears 7 times in the daemon slice.
- **Verification**: Three kill_group copies exist (processes/host.rs:33-40 guarded by leads_group; runner.rs:280-288 and terminal/orphans.rs:41-45 unguarded) and the pid conversion idiom repeats (host.rs:25,34,44, pty.rs:71, lavish/runtime.rs:153). The differences look intentional: runner kills the group of its own just-spawned child, which may already be dead as leader while members remain, and leads_group would refuse that, so routing everything through the guarded copy would change behaviour. Only a pid_of helper is a safe extraction.
- **Impact**: The rule for safely killing a process group lives in one copy, and the other two kill_group functions skip it, so a reader cannot tell whether the difference is on purpose. A fix to the kill policy has to be made in three places.
- **Refactor direction**: Expose `pid_of(u32) -> Option<Pid>` and a single `kill_group(pid, Signal)` (with the leads_group guard opt-in or default) in processes/host.rs, and call them from runner.rs, terminal/orphans.rs, terminal/pty.rs and lavish/runtime.rs.
- **Severity & priority**: Low · priority 15 · confidence 0.7
- **Status**: fixed (pid helper only, per the checker: the kill_group guards differ on purpose)

### `r3-state-api-4` — Hidden per-process state changes a method's behaviour; in-memory map never pruned

- **Category**: State management
- **Pattern**: Hidden per-process state changes a method's behaviour; in-memory map never pruned
- **Location**: crates/overlord/src/session_host.rs: RpcHost.opened (l.229), open_home (l.264-277), start (l.281-300), opened (l.254-260)
- **Evidence**: RpcHost.opened (cwd,label per session) is filled only by open_home in this process, and never removed: stop and stop_for_relaunch delegate to the backend (l.304-310) and no code touches `opened` besides insert and get. start() builds SpawnSpec.cwd and .label from it, so the same call start(pane, launch) sends a different spec depending on whether this process earlier ran open_home for that pane (the field comment says "empty in a verb that only knows the name"; the start doc says the supervisor's own copy wins).
- **Verification**: RpcHost.opened is written only by open_home (session_host.rs:266-270), read by start (session_host.rs:282), and never removed: stop and stop_for_relaunch just delegate (session_host.rs:302-308). The dependency is documented (field comment at line 229; the start doc says the supervisor's copy wins), launch.cwd takes precedence, and a re-open overwrites the entry, so stale data is unlikely and the leak is tiny. Pruning on stop could change the spec of a later start() for the same pane that has no open_home in between, so the fix is not clearly behaviour-preserving.
- **Impact**: A caller cannot tell from start's signature that its output depends on an earlier open_home in the same process. An overlordd run keeps an entry for every session it ever opened until restart, and a stale label/cwd from a first open is re-sent on later starts.
- **Refactor direction**: Pass cwd and label explicitly in Launch, or drop the cache and let the supervisor fill them (it already keeps its own copy). Otherwise remove the entry when the session ends.
- **Severity & priority**: Low · priority 15 · confidence 0.7
- **Status**: declined: no behaviour-preserving fix (see verification)

### `r3-clarity-daemon-4` — Inconsistent naming scheme for setting-key and default constants

- **Category**: Code clarity
- **Pattern**: Inconsistent naming scheme for setting-key and default constants
- **Location**: crates/overlord/src/config/stored.rs:94-381
- **Evidence**: Keys carry a _SETTING suffix in ~40 constants (QUEUE_SETTING, STUCK_SETTING, NOTE_TTL_SETTING) but not in others (POOL_SIZE 95, WATCHERS_INTERVAL 117, ADMIN_MERGE_WINDOW 178, PROTECTED_PUSH_WINDOW 197, UPGRADE_AUTO 275). Defaults are named by unit (QUEUE_MINUTES 98, NOTE_TTL_DAYS 372) or by _DEFAULT (WATCHERS_INTERVAL_DEFAULT 120, POOL_SIZE_DEFAULT 287). So QUEUE_MINUTES is an i64 default while WATCHERS_INTERVAL is a &str key; two key strings ('reviewers.pool_size' 95, 'tickets.documentalist_close_after_idle' 170) use snake_case among kebab-case keys.
- **Verification**: The naming is mixed: POOL_SIZE (stored.rs:95), WATCHERS_INTERVAL (stored.rs:117) and ADMIN_MERGE_WINDOW (stored.rs:178) are keys without the _SETTING suffix, while QUEUE_MINUTES (stored.rs:98) is a default; 'reviewers.pool_size' and 'tickets.documentalist_close_after_idle' (stored.rs:170) are snake_case keys among kebab-case ones. Every change would land in off-limits config/stored.rs.
- **Impact**: A reader cannot tell a key from a default by its name; passing a key where a default is expected is caught only by type, and the mixed key spellings invite typos in hand-written rows and docs.
- **Refactor direction**: Adopt one scheme (key: <NAME>_SETTING, default: <NAME>_DEFAULT or <NAME>_<UNIT>) across the file and rename the outliers; stored key strings stay unchanged (the two snake_case keys are persisted, so document them rather than rename).
- **Severity & priority**: Low · priority 12 · confidence 0.8
- **Status**: deferred: files held by other tickets during the scan

### `r3-complex-api-11` — Branchy parser/command

- **Category**: Appropriate complexity
- **Pattern**: Branchy parser/command
- **Location**: crates/overlord/src/cli/lavish.rs: parse (l.51-100); cli/doctor.rs: run (l.21-96); cli/review.rs: verdict (l.130-237); api/routes/mcp_servers.rs: view (l.36-94)
- **Evidence**: lavish::parse 50 lines/21 decisions nesting 4; doctor::run 76 lines/19; review::verdict 108 lines/19; mcp_servers::view 59 lines/20.
- **Verification**: The evidence is mixed. lavish.rs:51-100 parse is a flat, readable match table whose decision count is inflated by or-patterns, so it is not a real defect. review.rs:130-237 verdict does mix argument parsing, authorization (l.159-176), recording (l.177-206) and best-effort notification and dispatch (l.207-233), so extracting the authorization gate and the notify block is a reasonable behaviour-preserving split. doctor.rs run and mcp_servers.rs view were not inspected in depth.
- **Impact**: Moderate CC 19-21 in operator-facing commands; each deserves splitting by option/section.
- **Refactor direction**: Extract per-flag handling and per-section reporting into helpers.
- **Severity & priority**: Low · priority 12 · confidence 0.5
- **Status**: fixed (review, doctor); lavish parse declined: checker found it a flat readable table; mcp_servers view is not my file

### `r3-complex-web-10` — Long component with many conditional flows

- **Category**: Appropriate complexity
- **Pattern**: Long component with many conditional flows
- **Location**: web/src/features/auth/LoginPage.tsx:28-96 LoginPage; web/src/features/notify/Centre.tsx:28-103 Row
- **Evidence**: LoginPage ~96 lines, ~27 decision-point tokens (ternaries/&&) for passkey/first-run/error states; Centre Row 75 lines, ~15
- **Verification**: The claim that states are 'interleaved with markup' is largely false for LoginPage: it already selects its state with early returns, one card per state (LoginPage.tsx:52 checking, :60 signed-in, :77 FirstPasskey, :84 sign-in form), and only the final form keeps a few ternaries (fresh, isError, waiting). Centre.tsx:28-103 Row has about 8 conditional renders, which is ordinary JSX. A minor readability point at most; extracting subcomponents would be safe.
- **Impact**: State branches interleaved with markup
- **Refactor direction**: Pick state with a discriminated union and render per-state subcomponents
- **Severity & priority**: Low · priority 12 · confidence 0.55
- **Status**: declined: LoginPage (features/auth) is not in my files and the checker found it already splits state with early returns; notify Centre Row is ordinary JSX (~8 conditionals), no change.

### `r3-dead-rustlib-1` — Unreferenced exported type

- **Category**: Dead code and unused artifacts
- **Pattern**: Unreferenced exported type
- **Location**: crates/overlord-core/src/guard/mod.rs: GitCall (lines 320-325)
- **Evidence**: `pub struct GitCall { pub sub: String, pub args: Vec<String> }` with a doc comment saying the checker resolves git subcommands into it. A word-bounded `rg -w GitCall` over crates/, web/src and packages/ finds only the definition at guard/mod.rs:322: nothing builds it, matches on it or names it in a signature, tests included. Round 2 reported this as r2-dead-rustlib-1 and deferred it only because guard tickets held the file. guard/** is now free, and the struct is still there unchanged.
- **Verification**: crates/overlord-core/src/guard/mod.rs:322 defines pub struct GitCall and a word-bounded search finds no other reference in crates/, web/src or packages/ (only docs/quality/scan-round-2.md). However the finding's claim that the file is free is wrong: guard/mod.rs is held by guard-secret-scan-base (held3.tsv:35, offlimits3.md lists overlord-core/src/guard/mod.rs), so the deletion must be deferred to that ticket.
- **Impact**: A reader working on the guard's git handling sees an exported type whose doc says the checker resolves git calls into it, then has to work out that nothing does. Because overlord-core is a library and the type is pub, rustc's dead_code lint can't report it.
- **Refactor direction**: Delete GitCall (guard/mod.rs:320-325). Nothing else changes, because it has no references.
- **Severity & priority**: Low · priority 12 · confidence 0.9
- **Status**: deferred: guard-secret-scan-base

### `r3-design-rustlib-5` — Duplicated logic (DRY): identical `prefixed` helper in two rule modules (r2-design-rustlib-4, still present)

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): identical `prefixed` helper in two rule modules (r2-design-rustlib-4, still present)
- **Location**: crates/overlord-core/src/guard/rules/dispatch.rs::prefixed (l.48-52); crates/overlord-core/src/guard/rules/gh.rs::prefixed (l.35-39)
- **Evidence**: Both bodies are `std::iter::once(head.to_owned()).chain(rest.iter().cloned()).collect()`, differing only in parameter name; both modules already import shared helpers from rules/context.rs.
- **Verification**: guard/rules/dispatch.rs:48-52 prefixed and guard/rules/gh.rs:35-39 prefixed have identical bodies (once(head).chain(rest).collect), differing only in the parameter name. Both files are free, and a shared helper in rules/context.rs would be a pure move.
- **Impact**: Two definitions of one helper inside the rules package.
- **Refactor direction**: Move one pub(crate) prefixed into guard/rules/context.rs (or guard/argv.rs) and import it in both modules.
- **Severity & priority**: Low · priority 12 · confidence 0.95
- **Status**: fixed

### `r3-complex-api-5` — Giant function holding declarative data

- **Category**: Appropriate complexity
- **Pattern**: Giant function holding declarative data
- **Location**: crates/overlord/src/cli/tree.rs: baseline (l.149-861)
- **Evidence**: A single 713-line function building the whole command tree as nested vec!/tuple literals with long string literals inline (only ~129 'decision' tokens are `=>`/&& inside literals); scout (l.61) is another 86-line one.
- **Verification**: baseline at crates/overlord/src/cli/tree.rs:149-861 is a 713-line declarative builder of the command tree, and scout at :61-146 is another. It is data rather than logic, so this is low. held3.tsv lists cli/tree.rs as off-limits (sec-node-hardening, touch-id-prompt-text), so a fix must be deferred to those tickets.
- **Impact**: Unreviewable in diffs, no way to test or reuse a subtree, slow to find a verb.
- **Refactor direction**: One fn per top-level group (version_group, upgrade_group, ...) as already done for scout, with baseline just composing them; or move help strings to constants.
- **Severity & priority**: Low · priority 10 · confidence 0.8
- **Status**: deferred: sec-node-hardening, touch-id-prompt-text

### `r3-complex-orch-5` — 8-parameter functions with lint allowed, same id-tuple repeated

- **Category**: Appropriate complexity
- **Pattern**: 8-parameter functions with lint allowed, same id-tuple repeated
- **Location**: crates/overlord/src/merge/slots/transitions.rs: attach (305-); crates/overlord/src/merge/train/lifecycle.rs: attach_in (91-); crates/overlord/src/store/task_links.rs: insert_pending (333-)
- **Evidence**: Each takes 8 parameters (db, key, slot_no/repo/base/pr/head|session/branch, now), all under allow(too_many_arguments, reason=...); attach and attach_in are called in sequence for one attach and re-take db, key, repo, base, slot_no, pr, now. attach alone is a closure-in-transaction with 6+ refusal branches.
- **Verification**: slots::attach (transitions.rs:305), train::attach_in (lifecycle.rs:91) and task_links::insert_pending (task_links.rs:333) each take 8 params; attach.rs:345 and :369 call attach then attach_in with the same key/repo/base/slot/pr/now. The allows carry a stated reason and insert_pending is called from a different context (transitions.rs:109), so the clump is only loosely shared. Changing signatures also touches attach.rs, which is held by github-app-overlordd, so the full direction is not safely doable.
- **Impact**: Same (workspace, repo, base, slot, pr) clump copied through 3 signatures; positional i64/&str arguments (slot_no, pr) are transposable without a compile error.
- **Refactor direction**: Introduce one `SlotPr<'_> { key, repo, base, slot_no, pr }` (or reuse the Slot row) and pass it plus `now` to attach, attach_in and insert_pending; split attach's refusal checks into `check_attachable(&Slot, repo, pr, head)`.
- **Severity & priority**: Low · priority 10 · confidence 0.55
- **Status**: deferred: github-app-overlordd

### `r3-complex-orch-6` — Parameter clump (db + notify pair) across notice helpers

- **Category**: Appropriate complexity
- **Pattern**: Parameter clump (db + notify pair) across notice helpers
- **Location**: crates/overlord/src/merge/slots/notices.rs: tell_orchestrator_on, tell_holder, tell_worker, tell_trains_ended_by_rename
- **Evidence**: tell_orchestrator_on and tell_holder take 6 params, tell_worker 5, tell_trains_ended_by_rename 5 with a nested for-in-for loop over (Train, Vec<Slot>) that builds two format! bodies (55 lines) and logs three variants; `db: &Mutex<Db>, notify: &dyn Notify` travel together through ~7 call sites.
- **Verification**: notices.rs tell_orchestrator_on/tell_holder/tell_worker take db + notify (+ optional sender) and tell_trains_ended_by_rename (155-205) has a nested for loop with two format! bodies. Call sites number far more than 7 (cli/merge.rs, merge/attach.rs, land.rs, pass.rs, ci_main/pass.rs, ...), many in files held by github-app-overlordd, so a Notifier signature change is not safely doable; only a local extraction of the loop body would be.
- **Impact**: Each notice variant repeats the db/notify pair and a `sender: Option<&str>` that is None in most calls.
- **Refactor direction**: Hold db+notify in a small `Notifier<'_>` and make sender a field/method; extract `tell_train_ended_to_slots` and `tell_train_ended_to_orchestrator` from the loop body.
- **Severity & priority**: Low · priority 10 · confidence 0.6
- **Status**: deferred: github-app-overlordd

### `r3-dead-rustlib-2` — Production export reached only from tests

- **Category**: Dead code and unused artifacts
- **Pattern**: Production export reached only from tests
- **Location**: crates/overlord-core/src/placement.rs: Target::named (lines 46-55)
- **Evidence**: `impl Target { pub fn named(name: &str) -> Target }` maps CENTRAL_TARGET to Target::Central and any other word to Target::Node. `rg -e '(\.|::)named\('` finds callers only in crates/overlord/src/tests/spawn_special/placement_guard.rs:254 and placement_nodes.rs:137,165,231. Production builds placement::Target through serde Deserialize on PlacementInputs, or matches it directly (placement.rs:206-207). The one production parser of the word `central` is node/move.rs:91-98 `Target::parse`, which sits on a separate `node::move::Target` enum and hard-codes "central" instead of using CENTRAL_TARGET. node/move.rs is off-limits (sec-node-hardening) and is cited here only as evidence.
- **Verification**: Target::named (crates/overlord-core/src/placement.rs:48-55) has callers only in tests: crates/overlord/src/tests/spawn_special/placement_guard.rs:254 and placement_nodes.rs:137,165,231; no production code calls it. Removing it requires editing placement_guard.rs, which held3.tsv:197-198 lists as off-limits (sec-node-hardening, touch-id-prompt-text), and a #[cfg(test)] gate would not reach the overlord crate's tests, so it cannot be fixed safely now. Minor dead-API friction, not a bug.
- **Impact**: The doc comment calls named() "the target a user names", which suggests the CLI or API parses user input through it. Nothing does, so a reader looking for where `--on central` is parsed is sent to the wrong function. Tests that build their placement targets through it are not testing a production entry point.
- **Refactor direction**: Move named() into the spawn_special test support, or have the tests write `Target::Central` or `Target::Node(name.to_owned())` directly, then delete it from placement.rs. Keep CENTRAL_TARGET, because node/enroll.rs:36 uses it.
- **Severity & priority**: Low · priority 10 · confidence 0.75
- **Status**: deferred: sec-node-hardening, touch-id-prompt-text

### `r3-design-rustlib-7` — Unnecessary indirection (KISS): wrapper function that only forwards

- **Category**: Design principle adherence
- **Pattern**: Unnecessary indirection (KISS): wrapper function that only forwards
- **Location**: crates/overlord-core/src/guard/mod.rs::record_spent (l.556-558)
- **Evidence**: `fn record_spent(ctx) -> Result<(), Stop> { record_protected_pushes(ctx) }` adds no logic; its two callers (l.517, l.543) and the Spend doc (l.476) name record_spent while the work is in record_protected_pushes (l.561).
- **Verification**: guard/mod.rs:556-558 record_spent only forwards to record_protected_pushes (mod.rs:561), with callers at mod.rs:517 and 543. The defect is in guard/mod.rs, which held3.tsv lists under guard-secret-scan-base, so it may only be reported as deferred. It is trivial and cosmetic.
- **Impact**: An extra hop readers must follow to find what a passing check records.
- **Refactor direction**: Inline: call record_protected_pushes directly and move record_spent's doc onto it.
- **Severity & priority**: Low · priority 8 · confidence 0.9
- **Status**: deferred: guard-secret-scan-base

### `r3-complex-orch-7` — Long function, 13 decision points

- **Category**: Appropriate complexity
- **Pattern**: Long function, 13 decision points
- **Location**: crates/overlord/src/merge/land.rs: land (825-927)
- **Evidence**: 103 lines, 13 branches, in the single longest function of merge/ (rg metric).
- **Verification**: merge/land.rs land (825-928) is ~103 lines, but the claim that it is the longest function in merge/ is false (merge_pr, 214-361, is ~147 lines) and ~13 branches is below the CC>15 medium bar. The file is held by github-app-overlordd and stale-check-reading, so it is rooted off-limits and not fixable now.
- **Impact**: Merge landing sequence is untestable in parts.
- **Refactor direction**: Extract the stages of the landing sequence into named helpers.
- **Severity & priority**: Low · priority 5 · confidence 0.6
- **Status**: deferred: github-app-overlordd, stale-check-reading

## Needs a human

- `r3-design-rustlib-1` — guard bypass through a repeated wrapper option; ticket `guard-alias-records-push`.
- `r3-state-rustlib-1` — `git config alias.p 'push origin main'` records a push that never ran and spends an ask-every-time yes; ticket `guard-alias-records-push`.
- `r3-state-web-1` — PluginFrame keeps one screen-wide subscription and follow state while SandboxFrame forwards `ready` from both pages during a plugin reload; ticket `quality-r3-minor-bugs`.
- `r3-react-core-1` — PartHistory's "2h ago" label never ticks (`Date.now()` in render); ticket `quality-r3-minor-bugs`.
- `r3-design-web-7` — ThemeSection revokes its object URL right after `click()`; ticket `quality-r3-minor-bugs`.
- `r3-design-rustlib-3` — processes/load.rs rejects `A+=1` as an assignment while the guard accepts it; ticket `quality-r3-minor-bugs`.
- `r3-complex-api-2` — `on_frame` returns early for an untyped frame before publishing the ToolResult it set, so passes run later; kept as is by the refactor, ticket `quality-r3-minor-bugs`.
- `r3-clarity-rustlib-7` — a wait/try_wait error on a started child reports exit 127 ("not found"); the constant is named, the code kept; ticket `quality-r3-minor-bugs`.

## Considered but not flagged

- `r3-complex-daemon-4` — crates/overlord/src/secrets/self_service.rs apply (367-458): Transaction closure with 3 levels of control flow and Result<Result<..>> return. Refuted: apply() (crates/overlord/src/secrets/self_service.rs:367-458) returns Ok::<_,Error>(Err(text)) from the tx on purpose: the doc comment (l.366-367) says a refusal commits its audit row. Returning the refusal inside Ok is the way to make the transaction commit, then outcome.map_err(Error::refused) surfaces it. Each exit path records its audit row (l.381, 410, 440). Branching is moderate (about 10), so this is not a meaningful defect, and an enum in place of Result<Result> would be cosmetic.
- `r3-complex-orch-8` — crates/overlord/src/swarm/waits.rs: settle_group (814-): 10-argument-like signature (7 params) on settle path. Refuted: settle_group does take 7 params with an accumulator `out: &mut Released` (crates/overlord/src/swarm/waits.rs:815-823), but the doc comment at waits.rs:812-814 states the reason: each slug joins `out` as its step lands so a failed release_notice (waits.rs:886, `?`) still counts the release recorded at waits.rs:881. Returning a per-group Settled value would lose those partial counts on the error path, so the suggested refactor is not behaviour-preserving as described. The file is also off-limits (held3.tsv: github-app-overlordd).
- `r3-complex-rustlib-3` — crates/overlord-db/src/history.rs: create_and_backfill (83-244): Long function with 5 inline row-mapping closures (migration-style backfill). Refuted: create_and_backfill (crates/overlord-db/src/history.rs:83-244) is documented as 'Step 54'. It is registered as a shipped migration step at crates/overlord-db/src/migrations.rs:553, and shipped migration steps are frozen by the brief's exclusions. Its column indexes also run once, against the fixed old schemas, so the 'column reorder breaks silently' impact does not apply.
- `r3-complex-rustlib-7` — crates/overlord-core/src/guard/rules/programs.rs: extra_wrapper (804-945); also plain_wrapper (967, cc≈21) and written_…: Giant match table in one function. Refuted: extra_wrapper's Option<Option<Vec<String>>> (crates/overlord-core/src/guard/rules/programs.rs:804) is deliberate. It carries #[expect(clippy::option_option, reason = "the three answers of `unwrap`...")] at 801-803, and the doc at 798-799 and 502 says it mirrors TS `null`. The function is a flat name-to-options table, not branching logic. The only residual is cosmetic: inline option lists for runuser, chrt and torsocks (838-850, 864-873, 881-892) next to named consts. A table-driven rewrite would be optional tidying.
- `r3-dead-web-1` — web/src/features/chat/EventLine.tsx: Props.findable (lines 39-43), default (67), branches at 73, 77-95: Unused parameter carrying dead branches: optional prop only a test passes. Refuted: the checker found no defect.
- `r3-react-core-2` — web/src/features/plugins/PluginFrame.tsx PluginFrame, theme Effect (lines ~210-219): RC-07/RC-08 exhaustive-deps suppressed for 'trigger' deps the Effect body never reads. Refuted: themeNow (PluginFrame.tsx:56-67) reads computed CSS custom properties and the dark class through getComputedStyle. The tokens are CSS-defined values that cannot be derived purely from `scheme`/`active`. Reading the DOM after commit in an Effect is the correct place for it, and the biome-ignore at :210 states this reason. Moving the read into render, as the finding suggests, would be worse: an impure DOM read during render. This is intentional, not a stale closure.
- `r3-react-core-3` — web/src/features/shell/Shell.tsx CloseRailOnNavigate (lines 38-46): RC-04/RC-07 Effect resets state on a prop change (route) with exhaustive-deps suppressed. Refuted: Shell.tsx:41 keys the Effect on pathname, and the biome-ignore gives the reason ('the route change is the trigger'). Syncing UI to router location is a legitimate Effect. Both proposed fixes fail. Calling setOpenMobile during render would update the useSidebar provider's state while a child renders, which React warns against. Closing only in the links' onClick would miss back/forward and programmatic navigation, a behaviour change. The extra commit on mobile navigation is negligible.
- `r3-state-daemon-4` — crates/overlord/src/titles.rs :: State.generations (l.199-200), Titler::title (l.271-302): Long-lived in-memory state never pruned for sessions that are gone. Refuted: titles.rs:336 already has Titler::retain_sessions, called from api/topics.rs:338 with the live roster to prune per-session state, so generations are not unbounded.
