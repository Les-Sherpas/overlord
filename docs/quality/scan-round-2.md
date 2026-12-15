# Code quality scan — round 2

**Config**: target=`crates/*/src`, `web/src` on main 43d072c (round 1 merged: #151, #152) · depth=thorough · focus=all · stack=react (react-core, react-architecture, react-tooling, web-platform) for `web/src`; no pack for Rust (generic categories) · find-model=`mimic/auto:medium` (28 reviewers: 6 generic categories × 4 slices `rustlib`/`orch`/`daemon`/`web`, plus 4 React lenses) · check-model=`mimic/auto:high` scout (34 checkers, batches of ≤7) · exclude=generated (`routeTree.gen.ts`, `api/schema.rs`, `packages/api`, `openapi.json`, `tokens.css`), vendored, build outputs, lockfiles, test code (read as evidence only), frozen migration steps, files other tickets held (coordinator `sec-quality-coordinator`)

**Summary**: 131 findings confirmed (2 high / 46 medium / 83 low), 6 uncertain, 21 refuted in verification. No Critical finding.

**High findings**: both are security behaviour bugs in the guard, which a behaviour-preserving round may not fix. Each went to its own ticket, opened by the main session: `r2-state-rustlib-1` → `guard-eval-remote-bypass`, `r2-arch-rustlib-1` → `guard-launches-spends-push-yes` (and the medium `r2-design-rustlib-1/2` → `clean-transform-drift`). Round 3 re-scans after they merge.

**Fixed in this round's pull request**: 84 fixed, 12 partly fixed, 4 handed to their own tickets, 26 deferred (files another ticket is changing), 5 declined (the fix would change behaviour, or the item is kept on purpose).

**Behaviour**: every change keeps behaviour, with one visual exception: in the composer, a stale "Press … again" stop hint no longer paints for a single frame (`r2-react-core-1`).

**Coverage**: each reviewer had a request budget, so slices were covered by targeted reads of their largest and most-connected files plus pattern searches, not a line-by-line read.

## Ranked findings

| rank | priority | severity | category | location | pattern | status |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 82 | high | Architecture coherence | crates/overlord-core/src/guard/mod.rs: Probe::record_protected_push (l.~260-266), bash_ve… | Leaky abstraction: a checker documented as pure writes through its Pr… (`r2-arch-rustlib-1`) | ticket: guard-launches-spends-push-yes |
| 2 | 82 | high | State management | crates/overlord-core/src/guard/rules/context.rs: Ctx::remotes_written (l.215-218), deeper… | Hidden state with mixed sharing semantics: a per-command-line fact ke… (`r2-state-rustlib-1`) | ticket: guard-eval-remote-bypass |
| 3 | 68 | medium | Design principle adherence | crates/overlord-core/src/clean.rs :: SHELLS (l.275), transform_in_words (l.357-378), tran… | Duplicated logic (DRY) with drift: a second, weaker shell-command wal… (`r2-design-rustlib-1`) | ticket: clean-transform-drift |
| 4 | 62 | medium | Architecture coherence | crates/overlord/src/merge/train.rs carried_merged:679-718 (UPDATE merge_slot SET state='m… | Leaky abstraction / shotgun surgery: slot state machine written outsi… (`r2-arch-orch-1`) | fixed (guard not added) |
| 5 | 58 | medium | Code clarity | crates/overlord/src/pins.rs: why_due (1469-1495), reason_of_due (762-771), end_due_with (… | Magic strings: pin end reasons as free-form phrases re-mapped by stri… (`r2-clarity-daemon-1`) | fixed |
| 6 | 58 | medium | Code clarity | crates/overlord/src/merge/slots/rows.rs:446 (fn event takes kind: &str); store/task_links… | Magic strings: merge_event kinds are free strings; the 'merged' kind … (`r2-clarity-orch-1`) | partly fixed: `event` still takes `kind: &str` (an enum would touch ~15 writers in merge/… |
| 7 | 58 | medium | Appropriate complexity | web/src/features/chat/Composer.tsx: Composer (lines 114-597) | God component: very long function, ~18 props, ~28 hook calls, est. CC… (`r2-complex-web-1`) | fixed |
| 8 | 58 | medium | Design principle adherence | crates/overlord/src/merge/admin_grants.rs level/window_minutes (L58-65), grant_for (L119-… | Duplicated logic (DRY): parallel admin-merge and protected-push grant… (`r2-design-orch-1`) | fixed |
| 9 | 58 | medium | Design principle adherence | web/src/lib/copy.ts:24-30 useCopy; web/src/inbox/../features/inbox/followups.tsx:546-557 … | Duplicated logic (DRY) with drift: clipboard write bypasses the one c… (`r2-design-web-1`) | partly fixed: unguarded callers declined (behaviour change: unguarded clipboard calls thr… |
| 10 | 55 | medium | Architecture coherence | crates/overlord/src/merge/train.rs (1496 LOC): body parsing pr_list/parse_carries:66-113,… | God module (mixed concerns), the train analogue of the pre-split slot… (`r2-arch-orch-2`) | fixed |
| 11 | 55 | medium | Architecture coherence | web/src/features/dock/DockProvider.tsx: DockApi (lines 48-145), DockProvider (197-346) | God Object (god context) / interface segregation gap (`r2-arch-web-1`) | fixed |
| 12 | 55 | medium | Code clarity | web/src/sw/worker.js:16 (PREFIX), :72 ("overlord-sw-activated"); web/src/sw/render.ts:17-… | Magic strings repeated across a protocol boundary (`r2-clarity-web-1`) | fixed |
| 13 | 55 | medium | Appropriate complexity | crates/overlord/src/guard/session.rs:268-375 reason | High cyclomatic complexity / two outputs set by side effect (`r2-complex-daemon-1`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 14 | 55 | medium | Dead code | crates/overlord/src/merge/slots/reviews.rs review_gate (l.328-332), review_state (l.366-3… | Unused parameters: a constant-valued parameter passed through ten fil… (`r2-dead-orch-1`) | deferred: github-app-overlordd (callers in cli/merge.rs, merge/{attach,followup,land,pass… |
| 15 | 55 | medium | Design principle adherence | crates/overlord/src/locks.rs:6 lock (the shared helper); private copies: crates/overlord/… | Duplicated Logic (DRY) — round-1 design-daemon-1 still present: the c… (`r2-design-daemon-1`) | partly fixed: the copies left are all in off-limits files, other crates, or are not the m… |
| 16 | 55 | medium | State management | web/src/features/cats/store.ts:7-69 (`cached`), web/src/features/reading/reading.ts:19-99… | Mutable globals: hand-rolled localStorage external stores repeated wi… (`r2-state-web-2`) | fixed (cats still does not follow other tabs; declined to change, see below) |
| 17 | 52 | medium | Appropriate complexity | crates/overlord/src/merge/slots/settle.rs:101-200 (fn settle) | Duplicated per-variant SQL in a long function with parallel matches (`r2-complex-orch-8`) | fixed |
| 18 | 52 | medium | Design principle adherence | crates/overlord-core/src/guard/argv.rs :: option_value (l.79-89); crates/overlord-core/sr… | Duplicated logic (DRY) with drift: two option_value helpers that disa… (`r2-design-rustlib-3`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 19 | 52 | medium | Design principle adherence | web/src/features/chat/keys.ts:2 MAC; web/src/features/dock/shortcut.ts:2-5 DOCK_SHORTCUT;… | Duplicated logic (DRY) with drift: Mac keyboard detection and the Cmd… (`r2-design-web-2`) | fixed |
| 20 | 50 | medium | Architecture coherence | crates/overlord/src/approvals.rs:19 (use crate::cli::Inputs), :38-57 (needs_approval), :8… | Inverted layering + shotgun surgery: the approval policy is keyed by … (`r2-arch-daemon-3`) | deferred: sec-session-isolation + sec-node-hardening (cli/mod.rs, cli/{access,tools}.rs) |
| 21 | 50 | medium | Appropriate complexity | crates/overlord/src/processes/runner.rs:465-574 queued; 296-378 run_command | Long function with nested loop/branch and duplicated exit (`r2-complex-daemon-4`) | fixed |
| 22 | 50 | medium | Appropriate complexity | crates/overlord/src/swarm/part_edit.rs:426-560 (fn next_layer) and :330-425 (fn patch_rul… | High cyclomatic complexity, one match arm per op with inline validati… (`r2-complex-orch-2`) | fixed |
| 23 | 50 | medium | Appropriate complexity | web/src/features/table/useDataTable.tsx: useDataTable (lines 102-445) | Parameter explosion: 20-field options object for a hook (`r2-complex-web-2`) | fixed |
| 24 | 50 | medium | Design principle adherence | crates/overlord/src/orchestrator/keep.rs:55-140 (KeepMemory, KeepOps, keep_standing) and … | Duplicated Logic (DRY): two standing-session keepers re-implement the… (`r2-design-daemon-3`) | fixed |
| 25 | 50 | medium | Design principle adherence | crates/overlord-core/src/clean.rs :: is_assignment (l.349-355); crates/overlord-core/src/… | Duplicated logic (DRY): three hand-written shell-assignment predicates (`r2-design-rustlib-2`) | ticket: clean-transform-drift (clean.rs, guard context.rs, processes/load.rs) |
| 26 | 50 | medium | State management | web/src/lib/notify.ts:19-39 (tabStore); web/src/lib/storage.ts:10-35 (readStored/writeSto… | Overly broad scope: tab-scoped storage adapter owned by the notificat… (`r2-state-web-3`) | fixed |
| 27 | 48 | medium | Appropriate complexity | crates/overlord/src/swarm/fallback.rs:363-515 (impl fn handle) | Long function mixing decisions, side effects and message prose (`r2-complex-orch-1`) | fixed |
| 28 | 45 | medium | Architecture coherence | crates/overlord/src/pins.rs:626-647 (pr_settled); crates/overlord/src/reviewer/dispatch.r… | Shotgun surgery / leaky abstraction: merge_slot table queried by raw … (`r2-arch-daemon-1`) | partly fixed: held/out-of-package sites left (listed below) |
| 29 | 45 | medium | Architecture coherence | crates/overlord-core/src/ticket_history.rs: slot_event_entry (l.289-404); producers crate… | Shotgun surgery / stringly cross-crate contract: merge-slot event kin… (`r2-arch-rustlib-2`) | deferred: github-app-overlordd (merge/{sequenced,land,mass_deletion}.rs) |
| 30 | 45 | medium | Code clarity | crates/overlord-core/src/guard/rules/dispatch.rs:534 (`format!("alias:{head}")`), 559 (`f… | Magic strings: stringly-typed namespace keys for the expansion-recurs… (`r2-clarity-rustlib-3`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 31 | 45 | medium | Appropriate complexity | crates/overlord/src/merge/slots/transitions.rs:237-345 (fn refresh) and :160 (fn attach, … | Long function; repeated per-field UPDATE blocks; 8 parameters (`r2-complex-orch-7`) | fixed (attach half refuted, untouched) |
| 32 | 45 | medium | Appropriate complexity | crates/overlord/src/swarm/hung.rs:334-430 (async fn hung_idle) | Deep nesting and long loop body with in-loop state machine (`r2-complex-orch-9`) | fixed |
| 33 | 45 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/programs.rs: fn extra_wrapper (l.804-~950) | High cyclomatic complexity: one match arm per wrapper program, mostly… (`r2-complex-rustlib-1`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 34 | 45 | medium | Appropriate complexity | web/src/features/dock/DockTabs.tsx: DockTabs (lines 73-308) and the tab map callback (lin… | Long function with type switch repeated in three places (`r2-complex-web-3`) | fixed |
| 35 | 45 | medium | Appropriate complexity | web/src/features/chat/Transcript.tsx: Transcript (lines 201-491) | Wide parameter list (15 props) in a long render function (`r2-complex-web-6`) | fixed |
| 36 | 45 | medium | Appropriate complexity | web/src/features/roles/columns.tsx: roleColumns (77-292); web/src/features/processes/colu… | Column factory functions of 200+ lines with many cell renderers inline (`r2-complex-web-10`) | fixed |
| 37 | 45 | low | Architecture coherence | web/src/features/shell/PageHeader.tsx:1-2; web/src/features/shell/strip.ts:1-2; web/src/f… | Leftover re-export shims after round 1 moves (four 'this path stays f… (`r2-arch-web-2`) | fixed (lib/utils.ts kept) |
| 38 | 42 | medium | Code clarity | crates/overlord/src/merge/train.rs:631,1031,1052,1092,1107,1153-1154,1171,1265-1268,1292,… | Magic strings: merge_train state literals inlined in SQL beside a Tra… (`r2-clarity-orch-2`) | fixed |
| 39 | 40 | medium | Appropriate complexity | crates/overlord/src/lavish/runtime.rs:363-477 ensure | Long function mixing startup phases (`r2-complex-daemon-7`) | fixed |
| 40 | 40 | medium | Appropriate complexity | crates/overlord/src/cli/review.rs:59-190 (fn verdict) | Long validate-then-act function (`r2-complex-orch-3`) | fixed |
| 41 | 40 | medium | Appropriate complexity | crates/overlord/src/swarm/dispatch.rs:500-590 (async fn start); :386 (dispatch_to, 9 para… | Too many parameters (12) plus long body (`r2-complex-orch-5`) | fixed |
| 42 | 40 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/dispatch.rs: fn dispatch (l.614-733) | Long dispatch function with many sequential guard stages (`r2-complex-rustlib-2`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 43 | 40 | medium | Appropriate complexity | web/src/features/chat/SessionChat.tsx: SessionChat (lines 40-321); web/src/features/chat/… | Long component with 13 hook calls and 13-field wide interface (`r2-complex-web-8`) | fixed |
| 44 | 38 | medium | Architecture coherence | crates/overlord/src/pins.rs:865-870 (open tickets' slug/worktree); crates/overlord/src/me… | Leaky abstraction: the subjects (tickets) table read by raw SQL from … (`r2-arch-daemon-2`) | fixed (non-held callers) |
| 45 | 38 | low | Code clarity | crates/overlord-core/src/guard/rules/dispatch.rs:523-533 expand_definition, 582-594 dispa… | Misleading names: Option<Option<_>> tri-state that encodes JavaScript… (`r2-clarity-rustlib-2`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 46 | 35 | medium | Appropriate complexity | crates/overlord/src/vigie/events.rs:177-251 receive | Long function, linear validation ladder with 6 params (`r2-complex-daemon-2`) | fixed |
| 47 | 35 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/git.rs: fn orchestrator_push (l.1058-1135, `plain_fo… | Duplicated short-flag cluster decoding in two functions of the same f… (`r2-complex-rustlib-7`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 48 | 35 | low | Architecture coherence | web/src/features/home/NeedsBand.tsx; web/src/features/home/NeedsYou.tsx (AskRow); web/src… | Shared ask widgets owned by the home feature (home<->workspace cycle)… (`r2-arch-web-4`) | fixed |
| 49 | 35 | low | Code clarity | crates/overlord/src/merge/train.rs:186-188 (carried_by_slot), 191-200 (carrying_slot_rows… | Misleading / inconsistent names for train lookups (carrying vs own sl… (`r2-clarity-orch-3`) | partly fixed: carrying_slot / train_of_slot_no renames deferred: github-app-overlordd |
| 50 | 35 | low | Dead code | web/src/features/table/useDataTable.tsx: useDataTable option `subRows` (lines 44, 115, 14… | Unused parameter carrying a dead branch and helper (option no caller … (`r2-dead-web-1`) | fixed |
| 51 | 35 | low | react-architecture | web/src/routes/_authed/sessions.$name.tsx:4-12 (Route, Chat) | Rule 18: an SPA route has no loader, so its reads start on mount and … (`r2-react-arch-1`) | fixed |
| 52 | 30 | medium | Appropriate complexity | crates/overlord/src/rpc/frames.rs:84-160 (FrameDecoder::push) | Streaming parser with ~28 sequential guards (`r2-complex-orch-10`) | fixed |
| 53 | 30 | medium | Appropriate complexity | crates/overlord-core/src/guard/rules/programs.rs: fn written_operands (l.151-270) | Very long function and deep nesting; per-program arms with inline opt… (`r2-complex-rustlib-3`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 54 | 30 | medium | Appropriate complexity | crates/overlord-core/src/prompt_layer.rs: fn delta (l.360-460) | Long function mixing diff algorithm and row construction; deep nesting (`r2-complex-rustlib-5`) | fixed |
| 55 | 30 | low | Architecture coherence | crates/overlord/src/merge/slots/rows.rs:3 (use super::transitions::live_or_refused), move… | Misplaced responsibility / intra-module cycle introduced by the slots… (`r2-arch-orch-3`) | fixed |
| 56 | 30 | low | Architecture coherence | web/src/features/artifacts/ArtifactCite.tsx (imports chat/CommentField, chat/CiteSelectio… | Bidirectional feature coupling chat<->artifacts; re-report of round 1… (`r2-arch-web-5`) | fixed |
| 57 | 30 | low | Architecture coherence | web/src/features/usage/ContextMeter.tsx:7,81; web/src/features/chat/Composer.tsx:36,39,581 | Feature-level cycle: a chat dialog owned by chat but drawn by usage, … (`r2-arch-web-6`) | fixed |
| 58 | 30 | low | Architecture coherence | web/src/features/settings/Callout.tsx (export Callout, line 16); importers web/src/featur… | Shared UI primitive owned by a feature (settings Callout), creating a… (`r2-arch-web-7`) | fixed |
| 59 | 30 | low | Code clarity | crates/overlord/src/telemetry/attributes.rs:8-37 (ATTR_KEYS); emitters in telemetry/gauge… | Magic strings: telemetry attribute keys typed as literals at each emi… (`r2-clarity-daemon-2`) | fixed |
| 60 | 30 | low | Code clarity | crates/overlord/src/swarm/worktree.rs:343 (`pub use ticket_branch as subject_branch, tick… | Inconsistent terminology: round-1 rename aliases keep two names per f… (`r2-clarity-orch-4`) | partly fixed: the subject_branch alias stays for cli/merge.rs and swarm/pr_facts.rs (held… |
| 61 | 30 | low | Code clarity | crates/overlord-core/src/guard/mod.rs:13-16,303,314 (module doc 'Left out…', Positional/e… | Misleading names: item docs that define guard items by their removed … (`r2-clarity-rustlib-1`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 62 | 30 | low | Code clarity | web/src/features/settings/VaultPane.tsx:45-46 (MINUTE_MS, HOUR_MINUTES); web/src/features… | Magic numbers: time-unit constants redeclared per file (`r2-clarity-web-5`) | partly fixed: usage/mimic-status.ts left (vendored) |
| 63 | 30 | low | Appropriate complexity | crates/overlord/src/sweeper/pass.rs:103-182 sweeper_pass | Long function with repeated early-return finish closure (`r2-complex-daemon-9`) | fixed |
| 64 | 30 | low | Dead code | crates/overlord/src/swarm/brief_notice.rs BriefFiles.profile (l.15-21), PreviousFiles.pro… | Unused parameters: a role-file slot that is None at every production … (`r2-dead-orch-2`) | fixed |
| 65 | 30 | low | Design principle adherence | crates/overlord/src/model/mod.rs:118-155 (McpRun, OmpMcp), 65-80 (Tools::McpOnly, MCP_SYS… | Speculative Feature (YAGNI): a trait, an implementation and a tools m… (`r2-design-daemon-2`) | fixed |
| 66 | 30 | low | Design principle adherence | crates/overlord/src/merge/admin_grants.rs Grant::covers (L52) and grant (L195) | Duplicated logic (DRY): ladder rule re-encoded as a string literal ou… (`r2-design-orch-2`) | fixed |
| 67 | 30 | low | Design principle adherence | web/src/lib/notify.ts:59-65 postFailure; web/src/features/dock/DockTabs.tsx:90-97 closeTa… | Duplicated logic (DRY): postFailure re-implemented inline (`r2-design-web-3`) | partly fixed: PromptPieces declined (behaviour change) |
| 68 | 30 | low | react-core | web/src/features/chat/Composer.tsx:313-317 (Composer, the `disarm()` effect) | RC-04 Effect with no dependency array resets state on every commit (`r2-react-core-1`) | fixed (derived during render; the only visible difference is that a stale "Press … again"… |
| 69 | 30 | low | State management | crates/overlord/src/swarm/hung.rs :: HungPass.episodes (l.500-512), hung_idle (l.335-434)… | Long-lived in-memory state never pruned for sessions that are gone (`r2-state-orch-1`) | declined: behaviour change |
| 70 | 30 | low | State management | web/src/lib/notify.ts:41 (notifications), web/src/features/chat/drafts.ts:5 (composerDraf… | Singleton with mutable state (module-level app stores, test reset inc… (`r2-state-web-1`) | fixed |
| 71 | 28 | low | Code clarity | web/src/features/sessions/TaskMenu.tsx:54-67 (subject prop, `title: task`, `ticket = word… | Inconsistent terminology (residual of round-1 clarity-web-1, partly f… (`r2-clarity-web-3`) | partly fixed: directory move not done (wide churn) |
| 72 | 28 | low | Design principle adherence | crates/overlord/src/swarm/start.rs lock (L28-30) | Duplicated logic (DRY): per-module poison-tolerant db lock copy left … (`r2-design-orch-5`) | fixed |
| 73 | 25 | low | Architecture coherence | web/src/features/table/DataTable.tsx:1-3 | Barrel named after a component that no longer exists; table module ha… (`r2-arch-web-3`) | fixed |
| 74 | 25 | low | Code clarity | web/src/features/inbox/InboxPage.tsx:149-155 (taskLinkOf), :165, :257; web/src/features/i… | Misleading name: a 'task link' that opens the session chat (`r2-clarity-web-2`) | fixed |
| 75 | 25 | low | Appropriate complexity | crates/overlord/src/watcher/run.rs:80-179 tick | Repeated guard clauses in a long function (`r2-complex-daemon-6`) | fixed |
| 76 | 25 | low | Appropriate complexity | web/src/components/ImageViewer.tsx: Viewer (lines 170-396) | Long function with interleaved gesture, fullscreen and zoom logic (`r2-complex-web-9`) | fixed |
| 77 | 25 | low | Dead code | crates/overlord/src/lavish/runtime.rs Lavish::at_version (l.344) and the version override… | Unreferenced export (test-only builder) (`r2-dead-daemon-10`) | fixed |
| 78 | 25 | low | Dead code | crates/overlord/src/swarm/worktree.rs l.341-343 (`ticket_worktree as subject_worktree`) | A leftover rename alias that is now removable (`r2-dead-orch-3`) | fixed |
| 79 | 25 | low | Dead code | web/package.json: dependencies["@shadcn/react"] (line 42) | Unused runtime dependency (`r2-dead-web-2`) | fixed |
| 80 | 25 | low | Dead code | web/src/features/table/rows.tsx: FlashTone (109), foldLabelOf (20), onControl (29); web/s… | Unreferenced exports reintroduced by the round-1 table split (round-1… (`r2-dead-web-4`) | fixed |
| 81 | 25 | low | react-core | web/src/features/chat/Composer.tsx:274-278 (Composer, `setChosen(null)` on `busy`) | RC-04 Effect resets state from a prop change (round-1 react-core-3 re… (`r2-react-core-2`) | fixed |
| 82 | 24 | low | Design principle adherence | crates/overlord/src/merge/train.rs members_of (L150-160), members_of_train (L162-172), ac… | Duplicated logic (DRY): three copies of the active-member query scaff… (`r2-design-orch-7`) | fixed |
| 83 | 22 | low | Architecture coherence | crates/overlord/src/processes/loop_.rs:18-21,52-62 (ProcessLoop::overlordd); crates/overl… | Circular dependency processes<->footprint, with the processes loop co… (`r2-arch-daemon-4`) | fixed |
| 84 | 22 | low | Code clarity | crates/overlord/src/merge/slots/plan.rs:142-158 (queue_order(slot, b)); swarm/waiting_on.… | Cryptic / overloaded single-letter names left by the round-1 rename (`r2-clarity-orch-5`) | fixed (swarm/waiting_on.rs part only; plan.rs is another package's) |
| 85 | 22 | low | Code clarity | crates/overlord-core/src/guard/rules/git.rs:361-420 git_handed (`let mut c = Ctx { cwd, .… | Cryptic names: a one-letter `c` context next to `ctx` in the same fun… (`r2-clarity-rustlib-4`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 86 | 22 | low | Code clarity | web/src/features/prompts/RoleFinalPrompt.tsx:24,34-41,76-99 (prop `profile: Profile`, tex… | Inconsistent terminology: profile vs role for one concept (`r2-clarity-web-8`) | fixed |
| 87 | 22 | low | Appropriate complexity | crates/overlord/src/swarm/restore.rs:210-310 (fn seed) | Long function; repeated record construction (`r2-complex-orch-11`) | fixed |
| 88 | 22 | low | Appropriate complexity | crates/overlord-core/src/guard/rules/git.rs: fn parse_push_args (l.838-905) | High-CC hand-written option parser with a long else-if chain (`r2-complex-rustlib-8`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 89 | 22 | low | Appropriate complexity | web/src/features/settings/Row.tsx: Row (lines 127-362) with useFocusKeptRow (lines ~60-12… | Long component: 236 lines, est. CC 43, mixes derived-state computatio… (`r2-complex-web-5`) | fixed |
| 90 | 22 | low | Dead code | crates/overlord/src/pins.rs end_due (l.1501-1509) | Unreferenced export (test-only wrapper) (`r2-dead-daemon-8`) | deferred: github-app-overlordd (swarm/pins_pass.rs) |
| 91 | 22 | low | Dead code | crates/overlord/src/swarm/parts.rs BY_MIGRATION (l.478-479) | An unreferenced export (`r2-dead-orch-5`) | fixed |
| 92 | 22 | low | Dead code | crates/overlord/src/swarm/fallback.rs FallbackOps::recorded (l.306, impl l.765); callers … | A trait parameter that no implementation reads (`r2-dead-orch-6`) | fixed |
| 93 | 22 | low | Design principle adherence | crates/overlord/src/swarm/set_model.rs StopFn (L39), sigterm (L42-48), stop_timeout (L51-… | SRP violation: generic process-stop primitives housed in the model-sw… (`r2-design-orch-3`) | fixed |
| 94 | 22 | low | react-architecture | web/src/features/chat/{Message.tsx:162,Group.tsx:45,Thinking.tsx:6,ToolCall.tsx:38,AskCar… | Rule 24: hand-written React.memo blanket while React Compiler is enab… (`r2-react-arch-3`) | partly fixed: removed the 2 provably redundant wrappers; the other 7 in my files stay |
| 95 | 22 | low | react-core | web/src/features/chat/Composer.tsx:247-256 | RC-04/RC-07 parent state seeded from a mount-only Effect with exhaust… (`r2-react-core-3`) | declined: behaviour change |
| 96 | 22 | low | State management | crates/overlord/src/guard/facts.rs :: thread_local ASKED, forget, fetch_argv (lines 266-2… | Mutable global (thread-local memo) with a manual reset at only one en… (`r2-state-daemon-1`) | deferred: github-app-overlordd (guard/facts.rs) |
| 97 | 22 | low | State management | crates/overlord-core/src/guard/shell.rs: thread_local BUDGET (l.249-252), parse (l.281-33… | Thread-local budget silently changes a public function's behaviour an… (`r2-state-rustlib-2`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 98 | 20 | low | Architecture coherence | crates/overlord/src/merge/slots/mod.rs:38-42 | Compatibility re-export shim with alias: ticket/session lookups expos… (`r2-arch-orch-4`) | deferred: github-app-overlordd (cli/merge.rs, guard/facts.rs, merge/land.rs import the re… |
| 99 | 20 | low | Code clarity | crates/overlord/src/session_files/entry.rs:122-124 (fn fields), bindings at 186, 213 (`f`… | Misleading/cryptic name: session_files `fields()` returns the nested … (`r2-clarity-daemon-3`) | fixed |
| 100 | 20 | low | Appropriate complexity | crates/overlord/src/swarm/worktree.rs:349-445 (fn ticket_worktree) | Long function mixing validation, setup, and two strategies (`r2-complex-orch-12`) | fixed |
| 101 | 20 | low | Appropriate complexity | crates/overlord-core/src/ticket_history.rs: fn slot_event_entry (l.289-405) and fn merge_… | Long function with a data-clump parameter list (7 params) and a table… (`r2-complex-rustlib-4`) | partly fixed: the parameter struct declined |
| 102 | 20 | low | Appropriate complexity | crates/overlord-core/src/guard/rules/tools.rs: fn tool_verdict (l.145-225); also crates/o… | Function does 4 unrelated checks in sequence with 5 params and nestin… (`r2-complex-rustlib-9`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 103 | 20 | low | Appropriate complexity | web/src/features/settings/PluginsPane.tsx: PluginRow (114-245); web/src/features/processe… | Long list row/dialog components with many conditionals (`r2-complex-web-11`) | declined: not cheap |
| 104 | 20 | low | Design principle adherence | crates/overlord/src/merge/ladder.rs minutes_as_seconds (L108-117); crates/overlord/src/me… | Duplicated logic (DRY): minutes-to-seconds conversion written three w… (`r2-design-orch-6`) | partly fixed: documented, not unified |
| 105 | 18 | low | Code clarity | web/src/features/usage/ForecastPlot.tsx:90, 141, 168, 205, 265, 323 (g: Geometry, 27 `g.`… | Cryptic single-letter name with two meanings (`r2-clarity-web-4`) | fixed |
| 106 | 18 | low | Appropriate complexity | crates/overlord/src/secrets/inventory.rs:152-247 inventory | Long aggregation function (`r2-complex-daemon-10`) | fixed |
| 107 | 18 | low | Appropriate complexity | crates/overlord-db/src/state/upgrade_fold.rs: fn command (l.157-225) | Event fold with row-literal duplication across arms (`r2-complex-rustlib-10`) | fixed |
| 108 | 18 | low | Dead code | crates/overlord/src/mesh.rs Mesh::with_timeouts (l.359-363) and the configurability of Ti… | Unreferenced export (`r2-dead-daemon-2`) | fixed |
| 109 | 18 | low | Dead code | crates/overlord-core/src/guard/mod.rs:GitCall (lines 320-325) | Unreferenced exported type (`r2-dead-rustlib-1`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 110 | 18 | low | Design principle adherence | crates/overlord/src/merge/train.rs ensure_train_for_slot (L1119-1122) and `pub use ensure… | Unnecessary indirection (KISS): transaction wrapper reachable only th… (`r2-design-orch-4`) | deferred: github-app-overlordd (cli/merge.rs) |
| 111 | 18 | low | react-core | web/src/features/cats/CatStripGate.tsx:67-71 | RC-04 null-input reset in a layout Effect, the pattern round 1 remove… (`r2-react-core-4`) | fixed |
| 112 | 18 | low | react-tooling | web/src/features/brief/Pinned.tsx:203; web/src/features/memory/MemoryPage.tsx:272; web/sr… | Rule 5: unchecked `as` casts narrowing UI component string values to … (`r2-react-tooling-3`) | fixed |
| 113 | 16 | low | Dead code | crates/overlord/src/watcher/calibration.rs Ticket::phases (l.89-110) | Unreferenced export (`r2-dead-daemon-6`) | fixed |
| 114 | 15 | low | Code clarity | crates/overlord/src/supervisor/stagnation.rs:323 detail(v: &Verdict), 361 diagnostic(v: &… | Cryptic names: single-letter parameters for domain values in supervis… (`r2-clarity-daemon-4`) | fixed |
| 115 | 15 | low | Code clarity | crates/overlord-core/src/guard/rules/context.rs:242-262 (struct Seen, from_trace, into_tr… | Inconsistent terminology: `Trace` and `Seen` for the same run record (`r2-clarity-rustlib-5`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 116 | 15 | low | Appropriate complexity | crates/overlord/src/watch429/sources.rs:287-391 mac_sightings; crates/overlord/src/orches… | Long function, 6 params, many branches (`r2-complex-daemon-11`) | fixed |
| 117 | 15 | low | Dead code | crates/overlord/src/config/row.rs When::is_not (l.438-443), WhenTest::IsNot (l.426-427) a… | Unreferenced export / unreachable variant in production (`r2-dead-daemon-3`) | fixed |
| 118 | 15 | low | Dead code | crates/overlord/src/swarm/worktree.rs l.343 (`ticket_branch as subject_branch`); crates/o… | Rename aliases kept for held files (`r2-dead-orch-4`) | deferred: github-app-overlordd (cli/merge.rs, swarm/pr_facts.rs) |
| 119 | 15 | low | Dead code | crates/overlord-db/src/lib.rs:Db::user_version (line 455) | Production API used only by tests (`r2-dead-rustlib-2`) | fixed |
| 120 | 15 | low | Dead code | web/src/lib/utils.ts (`export { cn } from "cn"`, line 1) | Near-orphan re-export module (second import path for one function) (`r2-dead-web-3`) | declined: kept on purpose — web/components.json's shadcn alias resolves `@/lib/utils`, so… |
| 121 | 15 | low | Dead code | web/src/components/page/PageHeader.tsx: HeaderEdge (line 21); web/src/features/reading/fo… | Unreferenced exported type and constant (`r2-dead-web-5`) | fixed |
| 122 | 15 | low | Design principle adherence | crates/overlord-core/src/guard/rules/dispatch.rs :: prefixed (l.47-52); crates/overlord-c… | Duplicated logic (DRY): identical `prefixed` helper in two rule modul… (`r2-design-rustlib-4`) | deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guar… |
| 123 | 15 | low | State management | crates/overlord-db/src/lib.rs: Db::open (l.340-378), the call `installed_exe(&std::env::c… | Ambient process input beside an explicit Env parameter (`r2-state-rustlib-3`) | fixed |
| 124 | 14 | low | Appropriate complexity | crates/overlord-core/src/prompt_doc.rs: fn parse (l.367-443) | Deeply nested parse with repeated span/At boilerplate (`r2-complex-rustlib-11`) | fixed |
| 125 | 14 | low | Dead code | crates/overlord/src/vocab.rs profile_title (l.343-350) | Unreferenced export (`r2-dead-daemon-5`) | fixed |
| 126 | 14 | low | Dead code | crates/overlord/src/footprint/scan.rs fingerprint_now (l.148-151) | Unreferenced export (test-only wrapper) (`r2-dead-daemon-7`) | fixed |
| 127 | 14 | low | react-tooling | web/src/htmlParser.ts:4-5 (browserHtmlParser) | Rule 5: double cast `as unknown as` at the DOM/HtmlParser port (`r2-react-tooling-4`) | fixed |
| 128 | 12 | low | Code clarity | web/src/features/chat/navigator/looks.ts:57-65 (noise), :104 (i * 31 + w), :116 (lineFill… | Magic numbers: unnamed hash constants and a repeated seed offset (`r2-clarity-web-7`) | fixed |
| 129 | 12 | low | Appropriate complexity | web/src/features/settings/SettingsPage.tsx (281-373, 15 props); web/src/features/processe… | Large wide-props pages (`r2-complex-web-12`) | declined: not cheap / cosmetic |
| 130 | 12 | low | Design principle adherence | crates/overlord-db/src/ids.rs :: IdTable (l.41-53), NearTable::Id (l.55-69), find_id/requ… | Speculative generality (YAGNI): one-variant table enum and an always-… (`r2-design-rustlib-5`) | deferred: sec-session-isolation (api/routes/panel.rs) |
| 131 | 10 | low | Dead code | crates/overlord/src/mimic/config.rs SETUP_DEFAULT_URL (l.25-26) | Unreferenced export (`r2-dead-daemon-4`) | deferred: sec-session-isolation (mimic/**, config/daemon.rs) |

### One defect, several lenses

- `r2-complex-web-2` (useDataTable: long hook plus the unused subRows option) also reported as `r2-dead-web-1`.
- `r2-arch-orch-1` (train code writing merge_slot / train states as SQL literals) also reported as `r2-clarity-orch-2`.
- `r2-design-daemon-1` (poison-tolerant lock copies) also reported as `r2-design-orch-5`.
- `r2-clarity-orch-4` (round-1 rename aliases) also reported as `r2-dead-orch-3`, `r2-dead-orch-4`.
- `r2-react-core-3` (Composer mount-only effect seeding cited) also reported as `r2-react-tooling-2`.

## Findings in detail

### `r2-arch-rustlib-1` — Leaky abstraction: a checker documented as pure writes through its Probe, so a read-only caller (the build detector) spends push authorisations

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: a checker documented as pure writes through its Probe, so a read-only caller (the build detector) spends push authorisations
- **Location**: crates/overlord-core/src/guard/mod.rs: Probe::record_protected_push (l.~260-266), bash_verdict/record_spent/record_protected_pushes (l.470-536); crates/overlord-core/src/guard/builds.rs: launches (l.136-170)
- **Evidence**: guard/mod.rs:1-5 says the checker is 'Pure: every fact about the host … comes through Probe'. But the Probe trait also has a write, record_protected_push, described as 'spends an ask-every-time yes'. bash_verdict calls it through record_spent whenever the verdict is None (l.481-484); check_code does the same (l.505-508). builds::launches (l.136-170) reuses check_bash with a Trace policy to find builds. The policy runs in addition to the rules, not instead of them (context.rs:348-351), so git.rs settle_push (l.1203-1229) still queues allowed protected pushes. The overlord host's `guard launches` (crates/overlord/src/guard/check.rs:177-197, whose doc says 'No rules run') passes a real HostProbe. That HostProbe's record_protected_push (guard/host.rs:362, 544-549) runs `overlord guard push-record`, which spends the yes (push_grants.rs:7, record_push l.303). The overlord-processes extension calls `guard launches` on every root-session bash call while the queue is on (extension/overlord-processes.ts:217). So one allowed `git push origin main` is recorded twice. Under ask-every-time, whichever hook runs first spends the single yes, and the other then sees protected_push=false.
- **Verification**: I traced the double record step by step. `bash_verdict` calls `record_spent` → `record_protected_pushes` → `probe.record_protected_push` whenever the verdict is None (overlord-core/src/guard/mod.rs:481-484, 521-535). `git.rs:1203-1228 settle_push` queues allowed protected pushes, and the policy runs on top of the rules, not instead of them (rules/context.rs:349-353). `builds::launches` (guard/builds.rs:136-170) calls `check_bash`. The host `launches` (overlord/src/guard/check.rs:177-197, doc says 'No rules run') passes a real `HostProbe`. Its `record_protected_push` (host.rs:362-379, 544-549) shells out to `guard push-record`, and `push_grants::record_push` (l.303-341) deletes an ask-every-time grant. The processes extension calls `guard launches` on every root bash call while the queue is on (extension/overlord-processes.ts:213-217). So a non-launch `git push origin main` spends the single yes twice, and whichever check runs second is refused or fails to record.
- **Impact**: The guard check and the processes hook both handle one allowed push to a protected branch. Under ask-every-time, a single authorised push can be refused, or the yes spent by the wrong hook. Under the other levels the push is written twice to the ticket history and the ladder log. More broadly, any new read-only use of check_bash or check_code (diagnostics, dry runs) has a hidden write. Nothing in the signatures shows this, because the write sits behind the facts-reading Probe.
- **Refactor direction**: Keep the checker pure. Have check_bash and check_code return the protected pushes they let through as part of their result, for example a `Passed { spent: Vec<(repo, branch)> }` alongside the verdict, instead of calling a Probe write. Remove record_protected_push from the Probe trait. Only the guard's own check path (crates/overlord/src/guard/session.rs and node_exec.rs) records the returned pushes; builds::launches ignores them.
- **Severity & priority**: High · priority 82 · confidence 0.85
- **Status**: ticket: guard-launches-spends-push-yes

### `r2-state-rustlib-1` — Hidden state with mixed sharing semantics: a per-command-line fact kept as a copied bool is lost across derived contexts

- **Category**: State management
- **Pattern**: Hidden state with mixed sharing semantics: a per-command-line fact kept as a copied bool is lost across derived contexts
- **Location**: crates/overlord-core/src/guard/rules/context.rs: Ctx::remotes_written (l.215-218), deeper (l.306-328), isolated (l.330-346); crates/overlord-core/src/guard/rules/git.rs: git_handed (l.392-400), pushes_to_scratch (l.760-763); crates/overlord-core/src/guard/rules/dispatch.rs: run_text (l.104-107), eval arm (l.458)
- **Evidence**: Ctx shares some per-line state through Rc<RefCell<..>> on Clone (written, protected_pushes, branches, aliases_written, defs) but keeps remotes_written as a plain bool that is copied (context.rs:5-6, 218). git.rs:396-400 sets it on the caller's &mut ctx and a local copy only. Every nested evaluation runs on a fresh copy: `eval` goes through run_text(&rest, &deeper(ctx, None, None)) (dispatch.rs:458), and run_text then calls run_script(&script, &mut ctx.clone()) (dispatch.rs:106). `bash -c` and code-file process calls use isolated(ctx, ..) (dispatch.rs:715, 1091; code.rs:212, 226), and git `!` aliases use deeper or shell_alias_child (git.rs:404-409). A `git remote set-url` / `git config remote.*.url` inside any of these sets the flag on a copy that is dropped, so a later `git push` in the same line reads remotes_written == false in pushes_to_scratch (git.rs:760). The remote's config file changes on disk whichever shell wrote it, which is the reason the comment at context.rs:200-204 gives for sharing `written`, yet this fact is not shared. The only test (tests/guard_rules.rs:2551-2564) covers the direct `a && b` form, where the same &mut ctx flows through. Derived contexts are built at more than 10 sites (context.rs deeper/isolated, git.rs 392/440/609, gh.rs 143, dispatch.rs 91/317/340/794/927/975/1072), and each one has to decide by hand which cells to re-allocate and which to share.
- **Verification**: I traced the path in the code. The `eval` arm calls `run_text(..., &deeper(ctx, None, None))` (dispatch.rs:458). Both `deeper` (`..ctx.clone()`, context.rs:~306-328) and `run_text` (`&mut ctx.clone()`, dispatch.rs:104-107) copy the plain `remotes_written: bool` (context.rs:218). `git_handed` sets the flag on that copy only (git.rs:396-400), so a later `git push` reads `false` in `pushes_to_scratch` (git.rs:761). The probe then returns the old scratch URL, so the push returns `Ok(None)` before the protected-push refusal (git.rs:1074-1076). The field's doc says "already ran in this shell", and `eval` runs in that same shell, so this is a guard bypass, not the intended copy semantics. The only test covers the direct `a && b` form (guard_rules.rs:2551-2555).
- **Impact**: Inferred, not run: `eval git remote set-url origin git@github.com:o/r.git && git push origin main` (or the same through `bash -c`) in a repository whose origin is currently a scratch bare repo passes pushes_to_scratch. The guard would then allow a push to the protected remote that the direct form refuses (git-push-protected). More generally, the sharing rules for each Ctx field are implicit, so the next per-line fact added as a plain field will drop the same way.
- **Refactor direction**: Give the facts a command line accumulates about the outside world one shared home, for example a `LineFacts { written, protected_pushes, remotes_written: Cell<bool> }` behind one Rc that every Ctx clone shares. Read and write remotes_written through it, and drop the double assignment at git.rs:398-399. Add guard_rules cases for the eval, `bash -c` and `!`-alias forms next to scratch_refuses_once_the_same_command_line_may_repoint_the_remote.
- **Severity & priority**: High · priority 82 · confidence 0.8
- **Status**: ticket: guard-eval-remote-bypass

### `r2-design-rustlib-1` — Duplicated logic (DRY) with drift: a second, weaker shell-command walker in the credential cleaner

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: a second, weaker shell-command walker in the credential cleaner
- **Location**: crates/overlord-core/src/clean.rs :: SHELLS (l.275), transform_in_words (l.357-378), transform_in_shell (l.381-399), transform_in_find (l.402-420); vs crates/overlord-core/src/guard/rules/programs.rs :: SHELLS (l.13) and guard/rules/dispatch.rs :: shell (l.1018-~1088), find_exec (l.991-1009)
- **Evidence**: clean.rs keeps its own list `SHELLS = [sh, bash, zsh, dash, ksh, ash]` while the guard's `programs::SHELLS` (already crate-visible, and clean.rs already imports `programs::unwrap`) also lists `mksh` and `fish`. clean.rs re-implements the `-c` option scan: transform_in_shell stops at the first non-option word, so in `bash -o pipefail -c 'cat f | base64'` the word `pipefail` ends the scan and the `-c` text is never read. dispatch.rs::shell does handle `-o NAME`, `+o`, `--rcfile` and `--init-file` taking a value. clean.rs also has its own `-exec/-execdir/-ok/-okdir` walk (l.406), duplicating dispatch.rs::find_exec (l.993). The module doc (l.12-14) says output_transform is what lets with_credentials refuse a command that re-encodes its output, and cli/credential.rs:364 relies on it.
- **Verification**: clean.rs:275 keeps `SHELLS` without `mksh`/`fish`, while the list in guard/rules/programs.rs:13 has both. clean.rs:381-399 (`transform_in_shell`) stops at the first word that is not an option, so `bash -o pipefail -c 'cat f | base64'` breaks at `pipefail`. That command then reaches `check_command` (cli/credential.rs:364) unrefused, while dispatch.rs:1018 (`shell`) handles `-o`/`+o`/`--rcfile`. The `-exec` walk at clean.rs:402-420 also copies dispatch.rs:991 (`find_exec`). I lowered severity to medium: the module doc (clean.rs:12-13) says any transform the deny-list does not name defeats it, and `TRANSFORMS` already lacks python, perl and node, so this drift is not the only way past the check. It is a medium duplication with drift.
- **Impact**: Each fix to shell-option parsing in the guard has to be made again by hand in clean.rs, and the two have already drifted. Commands such as `mksh -c '… | base64'`, `fish -c …` or `bash -o pipefail -c '… | base64'` pass output_transform, so a credential is printed in a re-encoded form the cleaner cannot mask.
- **Refactor direction**: Use `guard::rules::programs::SHELLS` in clean.rs instead of the local copy. Pull the 'which option cluster gives the -c text / where the operands start' scan out of dispatch.rs::shell into one shared helper in guard/rules/programs.rs (next to `unwrap`), and have both dispatch.rs::shell and clean.rs::transform_in_shell call it. Do the same for the find -exec body extraction.
- **Severity & priority**: Medium · priority 68 · confidence 0.85
- **Status**: ticket: clean-transform-drift

### `r2-arch-orch-1` — Leaky abstraction / shotgun surgery: slot state machine written outside merge/slots

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction / shotgun surgery: slot state machine written outside merge/slots
- **Location**: crates/overlord/src/merge/train.rs carried_merged:679-718 (UPDATE merge_slot SET state='merged' at 690), carried_settled_outside:722-770 (UPDATE merge_slot SET state=?1 at 750), requeue_carried:517-545 (UPDATE merge_slot at 531), set_carried_head:640 (668), carried_left_behind:771-792 (783); vs crates/overlord/src/merge/slots/settle.rs settle:101-199 and slots/transitions.rs set_state:133-151
- **Evidence**: Round 1 split slots.rs so slot SQL and transitions live in merge/slots/, but train.rs still issues 5 raw `UPDATE merge_slot` statements, 2 of them state transitions. carried_settled_outside re-implements settle.rs's Merged{called:false}/Closed branch: same state mapping (Merged/'merged-outside', Cancelled/'closed-outside'), same raw UPDATE of state/note/phase_ts/updated_ts, same event() call and same crate::store::task_links::settle_slot_link call — but without settle's optimistic guard (`AND state=?5 AND updated_ts=?6`). carried_merged writes state='merged' directly instead of via transitions::set_state. (merge/land.rs:1064,1123 also write slot state directly; land.rs is off-limits, github-app-overlordd.)
- **Verification**: train.rs writes merge_slot directly in five places: requeue_carried:531, set_carried_head:668, carried_merged:690 (state='merged'), carried_settled_outside:750 (state=?1) and carried_left_behind:783. carried_settled_outside repeats settle.rs:101-199's Merged{called:false}/Closed mapping (Merged/'merged-outside', Cancelled/'closed-outside'), its UPDATE, its event() call and its settle_slot_link call, but without the `AND state=?5 AND updated_ts=?6` guard settle.rs uses. Whether the missing guard is a real race is not proven: the function runs in a transaction after end_member. The duplication and the leaked slot state machine are real.
- **Impact**: A change to what settling a slot as merged/closed means (a new column, event, or link side effect) must be found and repeated in slots/settle.rs and train.rs; the copies have already drifted (the concurrency guard exists in one copy only).
- **Refactor direction**: Expose a pub(crate) slots::settle_outside(db, key, slot, merged, now) / mark_merged(db, key, slot, note, now) from merge/slots (built on set_state + event + settle_slot_link) and have train.rs's carried_* functions call it, keeping only merge_train_member SQL in train.rs.
- **Severity & priority**: Medium · priority 62 · confidence 0.85
- **Status**: fixed (guard not added)

### `r2-clarity-daemon-1` — Magic strings: pin end reasons as free-form phrases re-mapped by string match, bypassing the PinEnd enum

- **Category**: Code clarity
- **Pattern**: Magic strings: pin end reasons as free-form phrases re-mapped by string match, bypassing the PinEnd enum
- **Location**: crates/overlord/src/pins.rs: why_due (1469-1495), reason_of_due (762-771), end_due_with (1529-1532), keep_source_pin (1115), Store::close callers (1227), raw SQL end_reason literals at 1023 ('replaced'), 1088 ('swept'), 1560 ('todo')
- **Evidence**: PinEnd (716-760) already names every pins.end_reason word with as_str/parse. Yet why_due returns Option<&'static str> phrases ("expired", "file gone", "ticket closed", "todo closed", "pull request done"), and reason_of_due turns them back into column words by string match with a catch-all `_ => "pr"`, so any new or misspelled phrase is silently stored as 'pr'. The same column is written with five more hand-typed literals ('replaced', 'swept', 'todo', "artifact"/"done" at 1115, "done" at 1227) instead of PinEnd::as_str. Pin kind has the same split: PinKind {Note, Doc} exists (194-209) but PinRow.kind is a String compared as `row.kind == "doc"` at 439, 801, 1049, 1176, 1183, 1481 and written as "doc"/"note" at 958.
- **Verification**: crates/overlord/src/pins.rs defines PinEnd with as_str/parse at 716-760, but `why_due` (1469-1495) returns `&'static str` phrases. `reason_of_due` (763-771) maps those phrases back to column words and sends any unmatched phrase to "pr" through `_ =>`. Further hand-typed literals write the same column: 'replaced' at 1023, 'swept' at 1088, "artifact"/"done" at 1115, "done" at 1227 and 'todo' at 1561. `row.kind == "doc"` appears at 439, 801, 1049, 1176, 1183, 1254 and 1480, although PinKind::parse exists at 201. The vocabulary for one concept is split three ways, and adding a reason does not fail to compile if a match arm is missed.
- **Impact**: Three vocabularies (phrase, column word, enum) for one concept; adding an end reason needs edits in why_due, reason_of_due and PinEnd, and a missed arm is stored as the wrong reason without any compile error.
- **Refactor direction**: Have why_due return Option<PinEnd> and derive the user-facing phrase (Due.why) from it; delete reason_of_due; bind PinEnd::as_str() as the SQL parameter wherever end_reason is written; parse PinRow.kind into PinKind once in pin_row and match on the enum. Stored words and the Due.why text stay identical.
- **Severity & priority**: Medium · priority 58 · confidence 0.9
- **Status**: fixed

### `r2-clarity-orch-1` — Magic strings: merge_event kinds are free strings; the 'merged' kind family is re-listed as an SQL literal in many places

- **Category**: Code clarity
- **Pattern**: Magic strings: merge_event kinds are free strings; the 'merged' kind family is re-listed as an SQL literal in many places
- **Location**: crates/overlord/src/merge/slots/rows.rs:446 (fn event takes kind: &str); store/task_links.rs:598; store/tickets.rs:680; merge/link_notice.rs:408; merge/train.rs:368,714,735,819; merge/slots/settle.rs:113 (also outside slice: watcher/calibration.rs:277, watcher/progress.rs:72, watcher/store.rs:432, telemetry/pass.rs:23-29)
- **Evidence**: `event(db, key, slot_no, now, "<kind>", detail)` is called with ~15 distinct literal kinds ("called", "attached", "head-moved", "merged-outside", "merged-in-train", ...). The set `('merged','merged-outside','merged-in-train')` that means 'this slot's pull request merged' is spelled out verbatim in store/task_links.rs:598, store/tickets.rs:680, watcher/progress.rs:72, watcher/store.rs:432, watcher/calibration.rs:277, and with 'closed-outside' added in merge/link_notice.rs:408 and telemetry/pass.rs TERMINAL. No enum or constant names the kinds, unlike SlotState which has LIVE_SQL.
- **Verification**: `merge/slots/rows.rs:446` `event` takes `kind: &str`. The merged-kind IN-list `('merged','merged-outside','merged-in-train')` is repeated verbatim in store/task_links.rs:598, store/tickets.rs:680, watcher/progress.rs:72, watcher/store.rs:432 and watcher/calibration.rs:277, and with 'closed-outside' added in merge/link_notice.rs:408 and the telemetry/pass.rs:25 TERMINAL array. Nothing names the set, unlike SlotState::LIVE_SQL at rows.rs:40. Some callers already use local constants (land.rs MERGED, callable.rs TOLD), so the kinds are named differently in each place.
- **Impact**: Adding a new way a slot merges (or renaming a kind) needs a hunt through 7+ SQL strings in 4 modules; a missed one silently stops counting that merge (tickets never show merged, watcher progress stalls). A typo in a kind literal compiles.
- **Refactor direction**: Introduce a `SlotEventKind` enum (as_str) in merge/slots/rows.rs, have `event` take it, and add `SlotEventKind::MERGED_SQL` (and a terminal list) next to `SlotState::LIVE_SQL`; replace each inlined IN-list with the constant. Behaviour unchanged.
- **Severity & priority**: Medium · priority 58 · confidence 0.85
- **Status**: partly fixed: `event` still takes `kind: &str` (an enum would touch ~15 writers in merge/{train,land,pass,...}, several held by github-app-overlordd); the kind consts exist for them to adopt

### `r2-complex-web-1` — God component: very long function, ~18 props, ~28 hook calls, est. CC 65

- **Category**: Appropriate complexity
- **Pattern**: God component: very long function, ~18 props, ~28 hook calls, est. CC 65
- **Location**: web/src/features/chat/Composer.tsx: Composer (lines 114-597)
- **Evidence**: One memo component spans ~484 lines, destructures 18 props, calls ~28 hooks (useAttachments, useArmedStop, useBuiltins, useChipEditor, useSend, useCompletions, useGhost, useComposerTools, …) and wires them together with inline closures (clear, onCompacted, onStarted, onEditorText). A branch scan (if/&&/||/??/ternary) finds about 65 decision points. Draft persistence, mount tracking, send, completion, attachments, hints and three dialogs are all in the one body.
- **Verification**: Composer at web/src/features/chat/Composer.tsx:114-597 is one ~484-line memo body. It destructures 17 props (abort…view) and makes about 28 hook calls (useState, useRef, a mount-tracking effect at 142-148, useAttachments, useArmedStop, useBuiltins, useChipEditor, useSend, useCompletions, useGhost, 5 useEffects at 239-313, …). It also renders three trailing dialogs. Round 1 deferred this as complex-web-3 only because chat/** was held; that hold is now lifted. A long function is not high by the rubric, so this is medium (CC > 15, mixed concerns).
- **Impact**: Every change to the composer means reading ~500 lines. The cross-hook wiring (mounted/lastSaved/draftAt in the `clear` callback) cannot be tested without rendering the whole component.
- **Refactor direction**: Extract the send/draft-lifecycle wiring (clear, draftAt, mounted, lastSaved) into one `useComposerDraft`/`useComposerSend` hook returning what the JSX needs. Move the three trailing dialogs and the hint/route rows into small child components that take only the props they use. Group the 18 props into 3-4 value objects (session identity, turn state, callbacks).
- **Severity & priority**: Medium · priority 58 · confidence 0.85
- **Status**: fixed

### `r2-design-orch-1` — Duplicated logic (DRY): parallel admin-merge and protected-push grant APIs remain after the shared ladder (round-1 design-orch-3, files now free)

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): parallel admin-merge and protected-push grant APIs remain after the shared ladder (round-1 design-orch-3, files now free)
- **Location**: crates/overlord/src/merge/admin_grants.rs level/window_minutes (L58-65), grant_for (L119-131), allowed (L136-152), grants (L156-162), grant/request/revoke (L167-335); crates/overlord/src/merge/push_grants.rs level/window_minutes (L53-60), grant_for (L122), allowed (L139), grants (L158), grant/request/revoke (L181-300)
- **Evidence**: Round 1 moved the level semantics into merge/ladder.rs (stance, rank, yes_holds, spent_by_use, Ladder::expiry), but both modules still expose the same 9-function public surface with the same bodies. `allowed` is the same `match stance(level(db,key)?) { Allow => true, Ask => match session { Some(s) => grant_for(..)?.is_some(), None => false }, Refuse => false }` in both files. `grants` is the same read_grants + filter(yes_holds) in both. `level`/`window_minutes` are one-line forwards to ADMIN_MERGE_LADDER / PROTECTED_PUSH_LADDER in both. Grant vs PushGrant share fields repo/session/level/granted_by/granted_ts/expires_ts and differ only by pr vs branch scope.
- **Verification**: admin_grants.rs and push_grants.rs both keep forwarding `level`/`window_minutes` functions (admin L59-66, push L53-60). Their `grant_for`, `allowed` and `grants` bodies are the same in both files (admin L119-162, push L121-162), and only the scope type and `covers` differ. `named_repo` is also copied word for word (admin L69-85, push L64-80). The duplication is in 2+ places, which makes it medium. Both files are free.
- **Impact**: A change to how a level is checked or listed (e.g. what `allowed` does for a caller without a session) has to be made twice and kept in step; the two copies can drift silently because each has its own tests.
- **Refactor direction**: Make the remaining shared flow generic over the scope: a `Grants<Scope>` (or a small trait with the table name, the scope column and `covers`) that provides level, allowed, grant_for and grants once, on top of Ladder; keep each module only for its table, scope and texts. Behaviour and SQL stay the same.
- **Severity & priority**: Medium · priority 58 · confidence 0.9
- **Status**: fixed

### `r2-design-web-1` — Duplicated logic (DRY) with drift: clipboard write bypasses the one copy helper

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: clipboard write bypasses the one copy helper
- **Location**: web/src/lib/copy.ts:24-30 useCopy; web/src/inbox/../features/inbox/followups.tsx:546-557 tellSent; web/src/features/brief/Note.tsx:222-240 cite; web/src/features/prompts/PromptPieces.tsx:169-183 CopyButton
- **Evidence**: lib/copy.ts documents useCopy as 'The page's one copy to the clipboard', yet three other sites call navigator.clipboard.writeText directly, each with its own success/failure postNotice. The copies drift: Note.tsx:225 and PromptPieces.tsx:172 guard `navigator.clipboard?.writeText(...) ?? Promise.reject(new Error("no clipboard"))` with the comment 'No clipboard on a page that is not a secure context', while lib/copy.ts:25 and followups.tsx:552 call `navigator.clipboard.writeText(...)` unguarded. On a non-secure origin `navigator.clipboard` is undefined, so those two throw a TypeError synchronously inside the click handler instead of reaching their failure notice.
- **Verification**: web/src/lib/copy.ts:11 calls itself the page's one clipboard copy and calls `navigator.clipboard.writeText` unguarded at :25. features/inbox/followups.tsx:552 is also unguarded. Note.tsx:225 and PromptPieces.tsx:172 add the `navigator.clipboard?.… ?? Promise.reject` secure-context guard themselves. So there are 4 hand-written paths that behave differently. useCopy has 6 callers: CopyText, Markdown, Note x2, FilePanel, notify/Details. On a non-secure origin the unguarded paths throw synchronously and never reach their failure notice.
- **Impact**: 4 hand-written clipboard paths with different behaviour; a fix to one (the secure-context guard) did not reach useCopy, which serves 6 callers (CopyText, Markdown code blocks, Note x2, FilePanel, notify/Details). Copy failures on a plain-http origin surface as uncaught errors instead of the 'couldn't be copied' notice.
- **Refactor direction**: Add to lib/copy.ts a non-hook `copyText(text): Promise<void>` that carries the secure-context guard (`navigator.clipboard?.writeText(text) ?? Promise.reject(...)`); have useCopy build on it, and have followups.tsx tellSent, Note.tsx cite and PromptPieces CopyButton call it with their own notices. Behaviour preserved except the unguarded paths now reach their failure branch.
- **Severity & priority**: Medium · priority 58 · confidence 0.88
- **Status**: partly fixed: unguarded callers declined (behaviour change: unguarded clipboard calls throw on a non-secure origin, a bug for its own ticket)

### `r2-arch-orch-2` — God module (mixed concerns), the train analogue of the pre-split slots.rs

- **Category**: Architecture coherence
- **Pattern**: God module (mixed concerns), the train analogue of the pre-split slots.rs
- **Location**: crates/overlord/src/merge/train.rs (1496 LOC): body parsing pr_list/parse_carries:66-113, member rows/queries:115-283, registration:323-492, carried lifecycle:505-792, merged_in_train_commits:794, Train type/rows:845-1061, ensure/attach/move/rename/declare/end:1073-1397, driver liveness:1408-1427, view train_view/TrainView:1428-1484, refresh_head:1485
- **Evidence**: About 45 pub fns in one file covering SQL row mapping for two tables (merge_train_member, merge_train), Carries-line parsing, slot-state transitions of carried slots, session liveness (imports store::sessions::{GONE_SECONDS, read_session}), and JSON views. It is imported by 8 of the 9 merge/slots submodules plus pass.rs, attach.rs, train_pass.rs, land.rs, swarm/status.rs, swarm/table.rs, swarm/waiting_on.rs, swarm/waits.rs, store/sessions.rs, store/workspaces.rs and cli/merge.rs, and calls back into slots (drop_carried_depends at 413, 1163).
- **Verification**: train.rs is 1496 lines and mixes several concerns: Carries parsing (pr_list:66, parse_carries:77), member and train row mapping (member_of:115, train_row:963), carried-slot lifecycle (requeue/drop/dissolve/carried_*:517-792), and the train lifecycle and views (ensure:1073, attach_in:1141, move_driver_in:1184, train_view). It is imported across merge/, merge/slots/*, swarm/* and cli/merge.rs, which mirrors the pre-split slots.rs. Splitting it into a directory and re-exporting from mod.rs keeps callers, including the held ones, unchanged.
- **Impact**: Every change to train membership, train lifecycle or train views edits the same 1.5k-line file; round 1 fixed this exact shape for slots.rs (arch-orch-1) but left its sibling, so the merge module now has two different organisations for the same kind of state.
- **Refactor direction**: Mirror merge/slots/: make merge/train/ a directory with rows.rs (Member, Train, row mappers, queries), carried.rs (register/drop/dissolve/requeue/carried_*), lifecycle.rs (ensure/attach/move_driver/rename/declare/end/merged_in), views.rs (train_view, TrainView, pr_list) and re-export from train/mod.rs so callers do not change.
- **Severity & priority**: Medium · priority 55 · confidence 0.8
- **Status**: fixed

### `r2-arch-web-1` — God Object (god context) / interface segregation gap

- **Category**: Architecture coherence
- **Pattern**: God Object (god context) / interface segregation gap
- **Location**: web/src/features/dock/DockProvider.tsx: DockApi (lines 48-145), DockProvider (197-346)
- **Evidence**: DockApi has 39 top-level readonly members covering at least 7 concerns: layout (mode, visible, width, frame, setFrame, frameWidth, setWidth, setFull, show, hide, fold, setSheetOpen), per-kind navigation (openFile, fileBack, fileForward, closeFiles, openArtifact, closeArtifacts, openNotifications, closeNotifications), plugin screens (registry, screens.open/close/setBadge/setSubtitle), item tabs (items.open/sync/close/drop/hosts/setHost/register), terminals, prompts, chat citation routing (citeChannels, registerCiteChannel, queueCite, takeQueuedCites) and focus requests (focus, focusAnswered). The provider also fetches pluginsQuery and wraps children in FileOpener. 27 non-test files call useDock/useDockOrNull, and most read 1-4 members, e.g. sessions/TicketPanel.tsx uses only openArtifact, sessions/TaskMenu.tsx only prompts, table/panelParts.tsx and inbox/InboxPage.tsx only mode+visible. This context is the hub of 9 bidirectional feature edges (dock<->artifacts, brief, files, notify, plugins, prompts, terminal): dock/Dock.tsx imports each body and each body imports dock/DockProvider.
- **Verification**: DockApi (web/src/features/dock/DockProvider.tsx:48-145) mixes layout, navigation, plugin screens, items, terminals, prompts, cite channels (citeChannels/registerCiteChannel/queueCite/takeQueuedCites at 131-140) and focus requests in a single context. The single memoised `api` (lines 301-335) re-renders all 27 useDock/useDockOrNull consumers, most of which read only 1-3 members (e.g. opener.ts:10, Pinned.tsx:131). This is 2+ unrelated concerns in one type, so medium.
- **Impact**: Adding any tab kind or cross-feature channel means editing DockApi, the provider's memo and Dock.tsx. Chat-to-brief citation plumbing sits in the dock, so the dock is coupled to chat's composer protocol. Every consumer re-renders when any of the 39 members changes.
- **Refactor direction**: Split DockApi into narrow contexts provided by the same DockProvider: a layout context (mode, visible, width, show/hide/fold, setFull), a navigation context (openFile, openArtifact, notifications, prompts, terminals, items), a plugin-screen context and a cite-channel context (citeChannels, registerCiteChannel, queueCite, takeQueuedCites, useCiteSink). The cite context could move to features/chat. Keep useDock as a compatibility read only while callers migrate, then switch each consumer to the narrow hook it needs. Behaviour is unchanged.
- **Severity & priority**: Medium · priority 55 · confidence 0.8
- **Status**: fixed

### `r2-clarity-web-1` — Magic strings repeated across a protocol boundary

- **Category**: Code clarity
- **Pattern**: Magic strings repeated across a protocol boundary
- **Location**: web/src/sw/worker.js:16 (PREFIX), :72 ("overlord-sw-activated"); web/src/sw/render.ts:17-18 (CACHE_PREFIX); web/src/pwa.ts:112 ("overlord-sw-activated"), :248 (CACHE_PREFIX)
- **Evidence**: render.ts declares CACHE_PREFIX = "overlord-shell-" with a doc saying it is 'the name every shell cache starts with, the worker's (sw/worker.js) and the kill switch's alike', but worker.js re-types the literal as its own `const PREFIX = "overlord-shell-"`. The page/worker message type "overlord-sw-activated" is a bare literal on both sides (worker.js:72 posts it, pwa.ts:112 matches it). The tests pin each side separately: worker.test.ts uses the literal "overlord-shell-abc123", pwa.register.test.ts uses the imported CACHE_PREFIX, pwa.test.ts the literal message type. render.ts already templates `__VERSION__` and `__PRECACHE__` into worker.js (render.ts:73-74), so the worker can receive these values the same way.
- **Verification**: render.ts:18 exports CACHE_PREFIX = "overlord-shell-", and its doc says the worker uses the same name. But worker.js:16 has its own literal `const PREFIX = "overlord-shell-"`, and renderWorker (render.ts:66-76) only fills in __VERSION__ and __PRECACHE__. The message type "overlord-sw-activated" is also a bare literal on both sides (worker.js:72, pwa.ts:112). Change one side and the kill switch at pwa.ts:248 or the reload offer breaks silently, with tests still passing (worker.test.ts types the literals itself).
- **Impact**: Changing CACHE_PREFIX in render.ts passes every test, yet the kill switch (pwa.ts:248) stops deleting the worker's caches, which still use the old literal; renaming the message type on one side silently stops the reload offer. The doc comment claims a single source that does not exist.
- **Refactor direction**: Make render.ts the one source: add `__CACHE_PREFIX__` (and an exported SW_ACTIVATED message-type constant rendered as `__ACTIVATED__`) placeholders that renderWorker fills like __VERSION__, have pwa.ts compare against the exported constant, and have worker.test.ts build its expected cache names from CACHE_PREFIX. Output bytes are unchanged.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: fixed

### `r2-complex-daemon-1` — High cyclomatic complexity / two outputs set by side effect

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity / two outputs set by side effect
- **Location**: crates/overlord/src/guard/session.rs:268-375 reason
- **Evidence**: 106-line fn, ~29 decision points (21 `Rule::` arms). A `let mut guard` label is reassigned inside 15 of the arms (`guard = "overlord guard"` ...) while the arm's value is the message text, so the rule-to-guard-label mapping and the rule-to-message mapping are interleaved; the `_` arm adds a nested if/else-if chain that also mutates `guard` and consults `verb_told`. One missed assignment silently yields the default "merge guard".
- **Verification**: crates/overlord/src/guard/session.rs:269 declares `let mut guard = "merge guard"`, and 14 match arms reassign it (lines 277–355) while the same arm also returns the message text. The arms that leave it alone (GitPushProtected, OrchestratorPush, GitConfigInjected, and `_` with verb_told) fall back to the default implicitly, so the rule→label mapping can only be read by scanning all 21 arms. Callers in guard/check.rs:108,123,136 and node_exec.rs:60 use only the joined string, so an exhaustive `guard_name(rule)` plus the text match keeps behaviour.
- **Impact**: Adding or changing a rule needs both outputs edited in one arm; the label choice is untestable apart from the long message strings.
- **Refactor direction**: Split into `fn guard_name(rule: Rule) -> &'static str` (exhaustive match) and `fn own_text(hit, standing) -> String`; drop the mutable `guard`.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first (crates/overlord/src/guard/session.rs)

### `r2-dead-orch-1` — Unused parameters: a constant-valued parameter passed through ten files

- **Category**: Dead code
- **Pattern**: Unused parameters: a constant-valued parameter passed through ten files
- **Location**: crates/overlord/src/merge/slots/reviews.rs review_gate (l.328-332), review_state (l.366-368), review_label (l.378-379), ask_review (l.485); crates/overlord/src/merge/policy.rs ReviewGate (l.171-176)
- **Evidence**: `pub fn review_gate(_db: &Db, _key: &str, _repo: &str) -> Result<ReviewGate, Error> { Ok(ReviewGate::Required) }` ignores all three parameters. `ReviewGate` has a single variant, `Required`, and its consumers only destructure it irrefutably (`let ReviewGate::Required = gate;` in review_state and review_label), so the value carries no information. The function's own doc says the gate is still passed around only because `cli/merge.rs` passes it. There are 10 call sites, each doing `let gate = review_gate(db, key, &slot.repo)?;` and passing `gate` on: merge/callable.rs:255, merge/slots/calls.rs:333, merge/slots/views.rs:44 and :120, merge/slots/reviews.rs:527, merge/attach.rs:382, merge/followup.rs:42, merge/land.rs:882, merge/pass.rs:264/284, cli/merge.rs:591. Round 1 (design-orch-1) is marked fixed: it removed ReviewGate::None and ReviewState::None, but the constant gate and its parameter are still present.
- **Verification**: merge/slots/reviews.rs:330-331 returns the constant `ReviewGate::Required` and ignores all three of its parameters. review_state (l.368) and review_label (l.379) only destructure it irrefutably, so the value carries no information. grep finds more callers than the finding listed: it also misses swarm/links.rs:180, swarm/status.rs:454 and swarm/waiting_on.rs:650, which puts the parameter in 13 files.
- **Impact**: Every review reader takes a fake policy argument and a fallible call that never fails. This suggests a per-repository gate setting exists when none does, and 10 call sites plus 3 signatures have to be kept in step.
- **Refactor direction**: Delete review_gate and ReviewGate. Drop the `gate` parameter from review_state, review_label and ask_review, then update the 10 callers. Behaviour does not change, because Required is the only value. Do it once the merge/* and cli/merge.rs files are free.
- **Severity & priority**: Medium · priority 55 · confidence 0.92
- **Status**: deferred: github-app-overlordd (callers in cli/merge.rs, merge/{attach,followup,land,pass}.rs)

### `r2-design-daemon-1` — Duplicated Logic (DRY) — round-1 design-daemon-1 still present: the crate's lock helper exists but most daemon code bypasses it

- **Category**: Design principle adherence
- **Pattern**: Duplicated Logic (DRY) — round-1 design-daemon-1 still present: the crate's lock helper exists but most daemon code bypasses it
- **Location**: crates/overlord/src/locks.rs:6 lock (the shared helper); private copies: crates/overlord/src/caller.rs:71 lock, crates/overlord/src/mesh.rs:166 lock, crates/overlord/src/vigie/events.rs:171 lock, crates/overlord/src/vigie/outbox.rs:381 OutboxLoop::lock; inline idiom e.g. crates/overlord/src/terminal/mod.rs (6 sites), daemon/events.rs (5), lavish/runtime.rs (5), daemon/compose.rs:174-204 (4), footprint/runner.rs (4), plugins/api.rs:35-54 (4), processes/runner.rs (4), telemetry/otel.rs (4), notice.rs:108-152 (3), lavish/capability.rs:93-134 (3), mcp_auth/login.rs:206, mcp_auth/probe.rs:170
- **Evidence**: Round 1 added `crate::locks::lock` ("The crate's one way to take a std mutex") and 22 files now import it. In the free daemon-slice files, 4 modules still declare their own private `fn lock` with the identical body `x.lock().unwrap_or_else(PoisonError::into_inner)`, and 32 files spell that same expression inline 68 times (counted with rg over the non-test, non-held daemon files), so the 'recover a poisoned mutex' policy is still restated in 36 places beside the helper meant to own it.
- **Verification**: crates/overlord/src/locks.rs:6 defines the crate's shared `lock` helper. Free files still declare their own identical copies: caller.rs:71, mesh.rs:166, vigie/events.rs:171 and vigie/outbox.rs:381. The inline `.lock().unwrap_or_else(PoisonError::into_inner)` idiom also recurs, e.g. plugins/api.rs:35-54 (4), daemon/compose.rs:174-204 (4), terminal/mod.rs:240-490 (6) and notice.rs:108-152 (3). The poison policy is therefore stated in many places instead of one: wide duplication, but no runtime risk.
- **Impact**: The helper does not hold the policy yet: logging poison or timing a lock still means editing three dozen files. New code copies whichever form it sees first, so the duplication keeps growing.
- **Refactor direction**: Replace each private `fn lock`/`OutboxLoop::lock` and each inline `.lock().unwrap_or_else(PoisonError::into_inner)` with `crate::locks::lock(&m)`, then drop the unused `PoisonError` imports. The behaviour is identical.
- **Severity & priority**: Medium · priority 55 · confidence 0.85
- **Status**: partly fixed: the copies left are all in off-limits files, other crates, or are not the mutex poison policy (listed below)

### `r2-state-web-2` — Mutable globals: hand-rolled localStorage external stores repeated with module-level snapshot caches and once-flags

- **Category**: State management
- **Pattern**: Mutable globals: hand-rolled localStorage external stores repeated with module-level snapshot caches and once-flags
- **Location**: web/src/features/cats/store.ts:7-69 (`cached`), web/src/features/reading/reading.ts:19-99 (`cached`, `started`), web/src/features/theme/colourTheme.ts:27-131 (`cached`, `started`)
- **Evidence**: Each file repeats the same store: createListeners() at module scope, a reassigned `let cached = { raw…, value }` snapshot memo keyed on the raw localStorage string, setters that call writeStored then notify, and (reading, theme) a `let started = false` guard plus a window 'storage' listener. The copies have already drifted: cats/store.ts registers no 'storage' listener, so a cats or roster change in another tab never notifies subscribers there, while reading.ts:88 and colourTheme.ts:126 do. `startReading(root)`/`startColourTheme(root)` silently ignore their `root` argument on any call after the first because of the module-level `started` flag (stories call them again).
- **Verification**: The same pattern appears three times: module createListeners, a raw-keyed `let cached` snapshot and write-then-notify (cats/store.ts:8-61, reading.ts:19-46, colourTheme.ts:27-48). The copies have drifted: only reading.ts:88 and colourTheme.ts:124 register a 'storage' listener, so cats/roster changes made in another tab are never notified. Ignoring `root` after the first start call is documented ('Once per page'), but the duplication and drift stand.
- **Impact**: Three copies of the snapshot/listener/cross-tab logic to keep consistent (one already is not); module-level `cached`/`started` persist across tests and stories with no reset.
- **Refactor direction**: Extract one `createStoredSetting(keys, parse)` in lib/ that owns the listeners, the raw-keyed snapshot memo and the cross-tab 'storage' subscription, and returns {now, subscribe, write, use}; build cats, cats roster, reading and colour themes from it, so the snapshot cache lives inside each instance and cats gains the same cross-tab behaviour.
- **Severity & priority**: Medium · priority 55 · confidence 0.8
- **Status**: fixed (cats still does not follow other tabs; declined to change, see below)

### `r2-complex-orch-8` — Duplicated per-variant SQL in a long function with parallel matches

- **Category**: Appropriate complexity
- **Pattern**: Duplicated per-variant SQL in a long function with parallel matches
- **Location**: crates/overlord/src/merge/slots/settle.rs:101-200 (fn settle)
- **Evidence**: ~97 logic lines, 23 decisions. The same `Settled` enum is matched four times in one function (ci_note, (state,kind,detail), UPDATE selection, link settlement); the three UPDATE statements repeat the `WHERE ... state=?5 AND updated_ts=?6` guard and param tuple, differing only in the SET clause. The Settled::Closed arm repeats settle_slot_link with only PrState differing from Merged.
- **Verification**: In merge/slots/settle.rs:103-200, `settle` matches `Settled` four times: ci_note at 104-111, (state,kind,detail) at 112-125, the UPDATE choice at 127-169 and link settlement at 174-197. Its three UPDATE statements repeat the `WHERE workspace=?3 AND slot_no=?4 AND state=?5 AND updated_ts=?6` guard with the same parameter tail, and the Merged and Closed arms both call settle_slot_link with only the PrState differing. That is duplicated logic on the optimistic-lock path.
- **Impact**: Adding a Settled variant needs 4 coordinated match edits; the optimistic-lock WHERE clause is duplicated 3 times.
- **Refactor direction**: Give Settled a method `plan(&self, slot) -> Plan { state, kind, detail, note, head_update }` and run one UPDATE built from the plan; move the post-write side effects to `fn after_settle(db,..)`.
- **Severity & priority**: Medium · priority 52 · confidence 0.8
- **Status**: fixed

### `r2-design-rustlib-3` — Duplicated logic (DRY) with drift: two option_value helpers that disagree on which occurrence wins

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: two option_value helpers that disagree on which occurrence wins
- **Location**: crates/overlord-core/src/guard/argv.rs :: option_value (l.79-89); crates/overlord-core/src/guard/rules/programs.rs :: option_value (l.785-796)
- **Evidence**: Both read `--name value` / `--name=value` from an argument list. argv.rs's (pub(crate), used by rules/overlord.rs) takes the LAST occurrence, 'as an argument parser keeps it' (rposition). programs.rs's private copy, with the same name, takes the FIRST occurrence (find_map over enumerate) and also accepts several spellings. It is used to read the command text of `sh -c` (l.836, l.930) and of `nix-shell --run/--command` (l.939).
- **Verification**: There are two functions named `option_value` in guard. argv.rs:80 takes one name and returns the last occurrence (`rposition`). programs.rs:786 takes several names and returns the first (`find_map`). The programs.rs one reads the command text of runuser `-c` (l.836), mise/asdf exec `-c` (l.930) and nix-shell `--run` (l.939). For a repeated `-c`, the guard may therefore inspect text other than what getopt-style parsing runs. Both files are under guard/**, which is free. A shared helper with an explicit choice of first or last occurrence preserves current behaviour.
- **Impact**: Two functions with the same name in one module tree return different values for repeated options. For a guard, reading the first `--run` when the program runs the last one means the checker inspects text other than what actually executes. Any fix to option parsing has to be made twice.
- **Refactor direction**: Have one `option_value(args, names: &[&str])` in guard/argv.rs that takes several spellings and states which occurrence it returns. Delete the programs.rs copy and call the shared helper, choosing explicitly (and checking against each program's real behaviour) whether first or last occurrence applies.
- **Severity & priority**: Medium · priority 52 · confidence 0.8
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-design-web-2` — Duplicated logic (DRY) with drift: Mac keyboard detection and the Cmd/Ctrl+Enter send shortcut

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY) with drift: Mac keyboard detection and the Cmd/Ctrl+Enter send shortcut
- **Location**: web/src/features/chat/keys.ts:2 MAC; web/src/features/dock/shortcut.ts:2-5 DOCK_SHORTCUT; web/src/features/asks/AskDialog.tsx:33-36 SHORTCUT + 573; web/src/features/chat/AskCard.tsx:16-17 SHORTCUT + 153; web/src/features/inbox/followups.tsx:542-543 SEND_KEY + 625
- **Evidence**: The expression `typeof navigator !== "undefined" && /Mac|iPhone|iPad/u.test(...)` is written 5 times. chat/keys.ts tests `navigator.userAgent`; the other 4 test `navigator.platform`, so the same device can be judged a Mac in one hint and not in another (iPadOS reports a Mac userAgent but platform 'MacIntel'/'iPad' differently across versions). The send shortcut is spelled '⌘↵' : 'Ctrl↵' three times (AskDialog, AskCard, followups) and its handler `event.key === "Enter" && (event.metaKey || event.ctrlKey)` is repeated at AskDialog.tsx:573, AskCard.tsx:153, followups.tsx:625.
- **Verification**: The Mac check `/Mac|iPhone|iPad/u.test(...)` is written 5 times. chat/keys.ts:2 tests userAgent. dock/shortcut.ts:3, asks/AskDialog.tsx:34, chat/AskCard.tsx:17 and inbox/followups.tsx:543 test platform, so detection can disagree between hints. The Enter+(metaKey||ctrlKey) send handler is repeated at AskDialog.tsx:573, AskCard.tsx:153 and followups.tsx:625. Duplication with drift in 2+ places is medium, not high.
- **Impact**: Changing platform detection or the send chord means editing 5 files across 4 features (chat, dock, asks, inbox); the userAgent/platform split already makes hints inconsistent.
- **Refactor direction**: Move MAC plus the hint spellings (ALT, SHIFT, CTRL, ALT_NAME, a SEND_SHORTCUT {aria, shown} and DOCK_SHORTCUT) into one shared module, e.g. web/src/lib/keys.ts (which already holds key helpers), with a single detection source, and an `isSendChord(event)` predicate used by the three Enter handlers.
- **Severity & priority**: Medium · priority 52 · confidence 0.9
- **Status**: fixed

### `r2-arch-daemon-3` — Inverted layering + shotgun surgery: the approval policy is keyed by CLI verb-path strings and depends on cli::Inputs

- **Category**: Architecture coherence
- **Pattern**: Inverted layering + shotgun surgery: the approval policy is keyed by CLI verb-path strings and depends on cli::Inputs
- **Location**: crates/overlord/src/approvals.rs:19 (use crate::cli::Inputs), :38-57 (needs_approval), :89 (digest)
- **Evidence**: approvals.rs is a domain module (user_approvals rows, digests, lapses), but it imports `crate::cli::Inputs` and decides policy with a `match path { "merge admin ask" | "merge push ask" | "rule set" | "secret set" | "cron add" … }` on hand-typed verb strings. The same literals are repeated in cli/access.rs:85,172,205,208,285 (access table and client inputs), in cli/tools.rs:228,317 (tool table) and in each verb's `registry.set("…")` (cli/merge.rs:1809, cli/rule.rs:27, cli/secret.rs:24, cli/cron.rs:112). The only consumer is cli/mod.rs:753.
- **Verification**: approvals.rs:19 imports crate::cli::Inputs, and needs_approval (approvals.rs:38-57) matches hand-typed verb strings that are repeated in cli/access.rs:85-208, cli/tools.rs:228/317 and the registry.set calls (cli/merge.rs:1809, rule.rs:27, secret.rs:24, cron.rs:112). Its only caller is cli/mod.rs:753. The unit test at approvals.rs:508-534 checks only approvals' own literals, not the registry, so renaming a verb would silently drop the gate. The fix needs edits to cli/mod.rs (sec-session-isolation) and cli/access.rs / cli/tools.rs (sec-node-hardening), which are off-limits.
- **Impact**: Adding or renaming a verb that acts for the user means editing 4-5 files kept in sync by string equality. A rename that misses approvals.rs silently drops the approval gate (needs_approval returns None), which is a security-relevant failure mode. The domain module also cannot be reused or tested without the CLI types.
- **Refactor direction**: Carry the approval reason on the verb's registry entry (next to its access class), so that cli/mod.rs reads `verb.approval` and approvals.rs keeps only the rows and the digest. Have digest take the stdin/files bytes, or a small struct owned by approvals, instead of cli::Inputs.
- **Severity & priority**: Medium · priority 50 · confidence 0.75
- **Status**: deferred: sec-session-isolation + sec-node-hardening (cli/mod.rs, cli/{access,tools}.rs)

### `r2-complex-daemon-4` — Long function with nested loop/branch and duplicated exit

- **Category**: Appropriate complexity
- **Pattern**: Long function with nested loop/branch and duplicated exit
- **Location**: crates/overlord/src/processes/runner.rs:465-574 queued; 296-378 run_command
- **Evidence**: `queued` is 110 lines, 16 branches, 5 parameters, nesting 5; the string `"cancelled before admission".to_owned()` is built three times in one loop for different exits (abort/timeout, settled_or_tick None, state.cancelled), and the no-queue path duplicates the CommandOpts/run_command call. `run_command` is 82 lines, 20 branches, mixing spawn, readers, deadline, group kill and exit-code mapping.
- **Verification**: processes/runner.rs:465-574 `queued` builds `Outcome::Refused("cancelled before admission")` three times (lines 506, 509, 515). It also repeats the `run_command`/`CommandOpts` call for the no-request path (489-500) and again after admission (551-561). In between, one body holds the request recording, the admission wait loop and a spawned watcher thread. Extracting a `wait_admission` step that returns an enum would preserve behaviour, and processes/ is not held.
- **Impact**: Admission wait loop and execution fallback are entangled; the three identical refusals make it hard to see which are distinct states.
- **Refactor direction**: Extract `wait_admission(deps, abort, queued_s) -> Admission` (Admitted | Cancelled | NoQueue) and keep `queued` as request -> wait -> run; a `const CANCELLED` / helper for the refusal.
- **Severity & priority**: Medium · priority 50 · confidence 0.8
- **Status**: fixed

### `r2-complex-orch-2` — High cyclomatic complexity, one match arm per op with inline validation

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity, one match arm per op with inline validation
- **Location**: crates/overlord/src/swarm/part_edit.rs:426-560 (fn next_layer) and :330-425 (fn patch_rule), :700 (fn promote_rules)
- **Evidence**: next_layer ~131 logic lines, ~50 decision points (CC well over 20) across 10 PartOp arms; AddRule arm alone runs 4 validations then builds an 11-field RuleLayer literal with `then`/`then_some` conditions inside a match inside a match. patch_rule has 6 params (p, layer, views, rule, patch, now), ~39 decisions, five sequential `if let Some(..) = &patch.x` blocks each with a nested `match shipped` guard. promote_rules (:700) 104 lines, 39 decisions, 5 params.
- **Verification**: part_edit.rs:426-560 `next_layer` is a 10-arm PartOp match: AddRule runs is_rule_id, check_text, check_examples, a duplicate check and check_place before an 11-field RuleLayer literal, and Restore and RestoreRule each repeat the `revisions(...).find(rev).ok_or_else(NotFound)` chain. `patch_rule` at :338 has 6 params and runs sequential `if let Some(patch.x)` blocks, each matching on `shipped`. Cyclomatic complexity is well over 15, which makes this medium. Nothing here risks a crash or blocks tests, so high does not hold, and load_layer reads the db for every op anyway.
- **Impact**: Every new PartOp or rule field grows one 130-line match; the validation of each op cannot be unit-tested without a DB (`db: &Db` is threaded just for Restore).
- **Refactor direction**: One function per PartOp arm (`set_block`, `add_rule`, `delete_rule`, `restore`, `reset`), next_layer reduced to dispatch; in patch_rule extract `patch_text/patch_examples/patch_when` taking (&mut RuleLayer, shipped, value); bundle (p, key, now) into an `EditCtx`.
- **Severity & priority**: Medium · priority 50 · confidence 0.7
- **Status**: fixed

### `r2-complex-web-2` — Parameter explosion: 20-field options object for a hook

- **Category**: Appropriate complexity
- **Pattern**: Parameter explosion: 20-field options object for a hook
- **Location**: web/src/features/table/useDataTable.tsx: useDataTable (lines 102-445)
- **Evidence**: A single function of ~344 lines takes a destructured options object of 20 keys (name, label, rows, columns, rowId, view, onView, groups, defaults, noun, selectable, bulk, subRows, counted, rowOptions, empty, …). It builds the table, selection, toolbar JSX, body JSX and selection bar, with est. CC 47. It returns JSX (`toolbar`, `body`) from a hook, with conditional expressions such as `selectable && phone && bulk !== undefined && !allOn && onScreen.length > 0`.
- **Verification**: useDataTable (web/src/features/table/useDataTable.tsx:103-445) still takes 19 destructured options (name…motion). It returns toolbar and body JSX, so one ~340-line hook builds the table model, the selection and the layout. Round 1 marked complex-web-1 'fixed' by moving the hook out of DataTable.tsx, but the long function remains. It has 4 page consumers (Inbox, Processes, Roles, Schedules), which raises the blast radius. Medium, not high: nothing here risks a runtime failure or blocks testing (dataTable.test.tsx already exercises it).
- **Impact**: A hook that mixes table state, selection logic and layout is hard to test without rendering. Adding a table option means touching a 20-key bag that every page already fills in.
- **Refactor direction**: Split into `useTableModel` (tanstack table, filtered/all counts, drawn/onScreen) and presentation helpers (`buildToolbar`, `TableBody`) that take the model. Group options into `{data}`, `{selection}`, `{labels}` sub-objects. Name the long phone-selectAll predicate.
- **Severity & priority**: Medium · priority 50 · confidence 0.75
- **Status**: fixed

### `r2-design-daemon-3` — Duplicated Logic (DRY): two standing-session keepers re-implement the same supervise/backoff loop

- **Category**: Design principle adherence
- **Pattern**: Duplicated Logic (DRY): two standing-session keepers re-implement the same supervise/backoff loop
- **Location**: crates/overlord/src/orchestrator/keep.rs:55-140 (KeepMemory, KeepOps, keep_standing) and crates/overlord/src/reviewer/pool.rs:36-110 (seconds, PoolMemory, PoolOps, pool tick)
- **Evidence**: Both modules declare a tick memory with the same `suspect: HashSet<String>` field ('pane read gone on the last tick: gone again on this one, it is dead') and the same `failed: HashMap<String, f64>` field. Both declare an ops trait whose `status(pane) -> BoxFuture<Option<SessionPane>>` method has an identical signature and doc, plus a `spawn` method. Both read `SPAWN_BACKOFF_SETTING`/`SPAWN_BACKOFF_SECONDS` and convert it to f64: keep.rs:97 does it inline with `as f64`, pool.rs:42 through a private `seconds` helper. Their import blocks are near-identical too (the clone detector flagged 2 shared 8-line windows: lock, Profile, BoxFuture, SessionPane, standing_sessions, stored_int, is_stopped/list_workspaces, Swarm, spawn_special).
- **Verification**: orchestrator/keep.rs:97-138 and reviewer/pool.rs:150-203 (keep_slot) repeat the same 'gone twice means dead' suspect-set logic and the same failed-spawn backoff check, including the same status-error early return. KeepMemory (keep.rs:59-64) and PoolMemory (pool.rs:47-52) both declare `suspect` and `failed`, and KeepOps and PoolOps both declare `status`. That is duplicated logic in two places, so medium. The claim that the two read the backoff differently is only cosmetic: an inline cast versus the `seconds` helper, with the same value.
- **Impact**: The rules 'two gone reads mean dead' and 'a failed spawn waits out the backoff' live in two places, and the two copies already read the backoff differently. A change to either rule (for example a jittered backoff, or a third standing role) must be made twice and kept in step.
- **Refactor direction**: Pull the shared liveness and backoff decision (a `SlotLife { suspect, failed }` with `gone_twice(slot, pane_status)` and `may_spawn(slot, now, backoff)`, plus one `seconds` setting reader) into a small module that both keep.rs and pool.rs call. The pool-only parts (size, starvation, retire) stay in pool.rs. The behaviour is unchanged.
- **Severity & priority**: Medium · priority 50 · confidence 0.8
- **Status**: fixed

### `r2-design-rustlib-2` — Duplicated logic (DRY): three hand-written shell-assignment predicates

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): three hand-written shell-assignment predicates
- **Location**: crates/overlord-core/src/clean.rs :: is_assignment (l.349-355); crates/overlord-core/src/processes/load.rs :: is_assignment (l.19-29); crates/overlord-core/src/guard/rules/context.rs :: assignment (l.377-391)
- **Evidence**: Three functions decide whether a word is `NAME=value` in front of a command. context.rs::assignment implements `^([A-Za-z_][A-Za-z0-9_]*)\+?=` and accepts `+=`. load.rs::is_assignment implements `^[A-Za-z_][A-Za-z0-9_]*=`. clean.rs::is_assignment checks a non-empty name made only of [A-Za-z0-9_] that does not start with a digit, so it rejects `A+=x`, which context.rs accepts. load.rs's module doc calls it 'the one definition both readers of a command line share', but clean.rs, which already imports from guard, rolls its own.
- **Verification**: There are three separate assignment predicates: clean.rs:349 (rejects `+=`), processes/load.rs:20 (`^[A-Za-z_][A-Za-z0-9_]*=`) and guard/rules/context.rs:378 (accepts `+=`). clean.rs already imports from guard but does not use `context::assignment`, so `A+=1 base64` takes `A+=1` as the program and lets `base64` through. Merging them into one helper that keeps each caller's rule under its own name is behaviour-preserving. Aligning clean.rs to accept `+=` would be a deliberate tightening.
- **Impact**: There is no single answer to 'is this an assignment'. A change to the rule, such as accepting `+=` (which bash allows before a command), must be found and made in three files, and the cleaner already disagrees with the guard: in `A+=1 base64` clean.rs takes `A+=1` for the program.
- **Refactor direction**: Keep context.rs::assignment as the single definition and express the two predicates through it (`assignment(w).is_some()`), or move one `is_assignment` next to it and have clean.rs and processes/load.rs import it. Where load.rs must not accept `+=`, give that difference an explicit name.
- **Severity & priority**: Medium · priority 50 · confidence 0.85
- **Status**: ticket: clean-transform-drift (clean.rs, guard context.rs, processes/load.rs)

### `r2-state-web-3` — Overly broad scope: tab-scoped storage adapter owned by the notification module, duplicated from lib/storage

- **Category**: State management
- **Pattern**: Overly broad scope: tab-scoped storage adapter owned by the notification module, duplicated from lib/storage
- **Location**: web/src/lib/notify.ts:19-39 (tabStore); web/src/lib/storage.ts:10-35 (readStored/writeStored/browserStore); web/src/features/notify/notify.ts:1-2
- **Evidence**: `tabStore` (sessionStorage StringStore) is defined in the notifications module but is the tab state store for unrelated features: pwa.ts:150,190,194 (reload loop guard, draft carry), main.tsx:58-59 (restore drafts), transcriptDepths.ts:2. Its try/catch read/write body is a line-for-line copy of readStored/writeStored in lib/storage.ts with sessionStorage swapped for localStorage. transcriptDepths reaches it through the re-export shim features/notify/notify.ts ('this path stays for chat's imports'), so chat's tab state depends on the notify feature.
- **Verification**: tabStore at lib/notify.ts:19-39 copies the try/catch bodies of readStored/writeStored (lib/storage.ts:10-29) line for line, with sessionStorage instead of localStorage. Unrelated features use it: pwa.ts:150,190,194, main.tsx:58-59, and chat's transcriptDepths.ts:2, which reaches it through the features/notify/notify.ts re-export shim (Composer.tsx:34 and Queued.tsx:13 also import that shim). None of these files are off-limits.
- **Impact**: Anyone looking for where tab-lifetime state is kept looks in lib/storage.ts and does not find it; the two adapters must be fixed in two places; chat → notify dependency exists only to reach a storage adapter.
- **Refactor direction**: Move tabStore next to browserStore in lib/storage.ts, built from one `webStore(storage: () => Storage)` helper; import it from there in pwa.ts, main.tsx, lib/notify.ts and transcriptDepths.ts, then repoint Composer/Queued to @/lib/notify and delete the features/notify/notify.ts shim.
- **Severity & priority**: Medium · priority 50 · confidence 0.85
- **Status**: fixed

### `r2-complex-orch-1` — Long function mixing decisions, side effects and message prose

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing decisions, side effects and message prose
- **Location**: crates/overlord/src/swarm/fallback.rs:363-515 (impl fn handle)
- **Evidence**: ~152 logic lines, ~20 decision points, 3 early-return FallbackEpisode literals repeating `entry: r.entry.clone(), ... session: None`. One body does: resolve target, refuse same-model, covered check, read DB model, thread lookup, put_override, move_to with rollback, then builds 10+ format! strings (with/in_thread/scope/ends) for two Owed notices. 7 map_or_else on `thread` recompute the same slug/none split.
- **Verification**: swarm/fallback.rs:363-515 `handle` does resolve, the same-model refusal, the covered check, the back-model read, the thread lookup, put_override, and move_to with drop_override rollback, then builds two Owed notices from about 10 format! strings. Three early-return FallbackEpisode literals repeat `entry: r.entry.clone() … session: None`. `thread` is split with map_or/map_or_else six times (with, in_thread, scope/ends, tag, subject, tracing). The state machine and the message prose are two concerns in one body. The FallbackOps trait already makes the decisions testable, so 'cannot be tested' is overstated.
- **Impact**: The fallback state machine (resolve, override-before-move, rollback on failed move) cannot be tested without also matching prose; the ordering invariant commented at put_override is buried mid-function.
- **Refactor direction**: Extract `episode_without_move(r, tell, lines)` for the 3 early returns, a `Wording::for_thread(thread)` struct that yields scope/ends/with/in_thread once, and `notices(a, r, fallback, back, thread)` returning (session Owed, main Owed); keep `handle` as resolve -> override -> move -> notices.
- **Severity & priority**: Medium · priority 48 · confidence 0.65
- **Status**: fixed

### `r2-arch-daemon-1` — Shotgun surgery / leaky abstraction: merge_slot table queried by raw SQL across 9 modules outside merge/

- **Category**: Architecture coherence
- **Pattern**: Shotgun surgery / leaky abstraction: merge_slot table queried by raw SQL across 9 modules outside merge/
- **Location**: crates/overlord/src/pins.rs:626-647 (pr_settled); crates/overlord/src/reviewer/dispatch.rs; crates/overlord/src/supervisor/stagnation.rs; crates/overlord/src/supervisor/tickets.rs; crates/overlord/src/telemetry/pass.rs; crates/overlord/src/watcher/calibration.rs; crates/overlord/src/watcher/progress.rs; crates/overlord/src/watcher/store.rs
- **Evidence**: `rg -l '(FROM|JOIN|UPDATE|INTO|DELETE FROM) merge_slot'` matches 29 non-test files: 11 under merge/ and 18 outside it (pins, reviewer, supervisor x2, telemetry, watcher x3, swarm x7, store x3, plus held guard/facts.rs and sweeper/broadcast.rs). For example pins.rs:pr_settled hand-writes `SELECT 1 FROM merge_slot q WHERE q.workspace=?1 AND q.repo=lower(?2) AND q.pr=?3 AND <settled_slot_sql!>` and also joins task_links. Round 1 `arch-daemon-1` (merge-slot lifecycle encoded as raw SQL outside merge/) is marked fixed, but only its state-set literals moved into a macro. The table's columns and join shape are still spread over these modules.
- **Verification**: Raw merge_slot SQL does live in production code outside merge/: pins.rs:634, supervisor/stagnation.rs:638, supervisor/tickets.rs:578-645, telemetry/pass.rs:102, watcher/progress.rs:69-84 (it re-derives the merged/called/granted stages from merge_event kinds), watcher/calibration.rs:128-243, watcher/store.rs:430, plus swarm/links,reconcile,self_close and store/*. The finding overcounts: reviewer/dispatch.rs:505 and watcher inserts at calibration:566, progress:143 and store:858 sit under #[cfg(test)]. Each query asks a different question and the 'settled' predicate is already shared through the settled_slot_sql! macro, so this is not one feature touching 5+ files. That rules out high; it is duplicated, uncompiled knowledge of the schema and its semantics, which is medium.
- **Impact**: Any change to the merge_slot schema or to what a 'settled'/'live' slot means has to be found and edited in about 18 files across 9 subsystems. A missed one reads stale or wrong slot state silently, because there is no compile-time link.
- **Refactor direction**: Give merge::slots (rows.rs) narrow query functions for the questions callers ask, e.g. `pr_settled(db, key, repo, pr)`, `live_slot_of(db, key, slug)` and `slots_of_ticket`, and replace the inline SQL in pins/reviewer/supervisor/telemetry/watcher with calls to them. Keep the SQL text unchanged so behaviour is preserved. Leave the call sites in held files (guard/facts.rs, sweeper/broadcast.rs) for their tickets.
- **Severity & priority**: Medium · priority 45 · confidence 0.6
- **Status**: partly fixed: held/out-of-package sites left (listed below)

### `r2-arch-rustlib-2` — Shotgun surgery / stringly cross-crate contract: merge-slot event kinds are untyped strings spread over the daemon's merge modules and matched by literal in core

- **Category**: Architecture coherence
- **Pattern**: Shotgun surgery / stringly cross-crate contract: merge-slot event kinds are untyped strings spread over the daemon's merge modules and matched by literal in core
- **Location**: crates/overlord-core/src/ticket_history.rs: slot_event_entry (l.289-404); producers crates/overlord/src/merge/slots/rows.rs:446 event(), transitions.rs:104,211,331,333,353,377, calls.rs:83,170, settle.rs:122, train.rs:671,1390, sequenced.rs:34 COLLISION, land.rs:68,70, mass_deletion.rs:47 ALLOWED, slots/rows.rs:339 HOLDER_MOVED
- **Evidence**: merge::slots::rows::event takes `kind: &str`. Callers pass raw literals ('ordered', 'attached', 'ready', 'cancelled', 'revoked', 'ci-override', 'called', 'dependency-waived', 'ci-red') or per-file consts (COLLISION, RENUMBERED, RENUMBER_ASKED, ALLOWED, HOLDER_MOVED). overlord-core's slot_event_entry re-spells about 17 of these kinds as match literals and returns None for anything else (`_ => return None`). Its only production caller is merge/slots/rows.rs:461. Nothing enumerates the kinds in one place: 'dependency-waived' is written as a literal twice (calls.rs:170, transitions.rs:418), and other kinds ('head-moved', 'extended', 'train-ended', …) are silently left out.
- **Verification**: `slot_event_entry` (overlord-core/src/ticket_history.rs:289-404) matches 18 kind strings with `_ => return None`. Its only production caller is merge/slots/rows.rs:461. The kinds are spread as literals and per-file consts: 'dependency-waived' is spelled at calls.rs:170 and transitions.rs:418, and COLLISION/RENUMBER_ASKED/RENUMBERED/ALLOWED/HOLDER_MOVED are consts at sequenced.rs:34, land.rs:68/70, mass_deletion.rs:47 and rows.rs:339. A typo silently drops a history line. The doc comment (l.285-287) says some events are left out on purpose, so the `None` arm itself is not a defect; the missing single enumeration is.
- **Impact**: Adding or renaming a slot event means editing the producer file, the core match, and any consts or literals in other merge files, across two crates. A typo or a missing arm does not fail to compile: the ticket history line simply disappears.
- **Refactor direction**: Declare one `SlotEvent` enum, with an `as_str` for the stored column, in overlord::merge::slots, and make rows::event take it. Move slot_event_entry next to it (it has a single consumer) and match on the enum exhaustively, so the compiler flags a new kind that has no history decision. Stored strings and output stay the same. The consts in sequenced.rs, land.rs and mass_deletion.rs become enum variants once those files are free.
- **Severity & priority**: Medium · priority 45 · confidence 0.7
- **Status**: deferred: github-app-overlordd (merge/{sequenced,land,mass_deletion}.rs)

### `r2-clarity-rustlib-3` — Magic strings: stringly-typed namespace keys for the expansion-recursion guard and written-alias map

- **Category**: Code clarity
- **Pattern**: Magic strings: stringly-typed namespace keys for the expansion-recursion guard and written-alias map
- **Location**: crates/overlord-core/src/guard/rules/dispatch.rs:534 (`format!("alias:{head}")`), 559 (`format!("fn:{head}")`); guard/rules/gh.rs:97, 152, 204 (`format!("gh:{…}")`); guard/rules/git.rs:401, 438, 601 (`format!("git:{…}")`); consumed by Ctx::expanding and Ctx::aliases_written (guard/rules/context.rs:198-200, 212)
- **Evidence**: Eight `format!` sites across three files build the keys `alias:`, `fn:`, `gh:`, `git:` by hand. The same `git:`/`gh:` key is used both to mark recursion in `ctx.expanding` (`ctx.expanding.contains(&key)`, gh.rs:98; git.rs:568) and to index `ctx.aliases_written` (gh.rs:101, git.rs:574, 603, 615). The key scheme is documented only in the `aliases_written` field doc ('by `git:<name>` and `gh:<name>`'); `expanding` is a plain `BTreeSet<String>`.
- **Verification**: Eight hand-built keys exist across three files: dispatch.rs:534 `alias:`, dispatch.rs:559 `fn:`, gh.rs:97/152/204 `gh:` and git.rs:401/438/601 `git:`. The same `gh:`/`git:` string indexes both `Ctx::expanding` (a BTreeSet<String>, context.rs:212) and `aliases_written` (BTreeMap<String,String>, context.rs:200); see gh.rs:98-101 and git.rs:568-574. The scheme is documented only in the field doc. The key-construction logic is duplicated across files and the namespace is invisible to the types, which fits medium. A typed key enum would be a behaviour-preserving fix.
- **Impact**: A misspelled prefix in one site (e.g. `gh:` vs `gh-`) compiles and silently turns off the self-expansion check or misses a written alias, changing guard verdicts; the coupling between the four namespaces and two maps is invisible to the type system.
- **Refactor direction**: Introduce `enum DefKey { ShellAlias(String), Function(String), GitAlias(String), GhAlias(String) }` (Ord, Clone) and type `expanding: BTreeSet<DefKey>` and `aliases_written: BTreeMap<DefKey, String>`; build keys only through the variants. Behaviour-preserving.
- **Severity & priority**: Medium · priority 45 · confidence 0.75
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-complex-orch-7` — Long function; repeated per-field UPDATE blocks; 8 parameters

- **Category**: Appropriate complexity
- **Pattern**: Long function; repeated per-field UPDATE blocks; 8 parameters
- **Location**: crates/overlord/src/merge/slots/transitions.rs:237-345 (fn refresh) and :160 (fn attach, 8 params)
- **Evidence**: refresh ~101 logic lines, 37 decisions, nesting 4 (tx closure > if let head > if/else > ...). Seven near-identical `db.conn().execute("UPDATE merge_slot SET <col>=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4", ...)` blocks (areas, size, eta, depends, note, head x2). attach has 8 params (db,key,slot_no,repo,base,pr,head,now); merge/train.rs:1141 attach_in also takes 8.
- **Verification**: merge/slots/transitions.rs:237-338 `refresh` repeats `UPDATE merge_slot SET <col>=?1, updated_ts=?2 WHERE workspace=?3 AND slot_no=?4` for areas, size, eta, depends and note, plus two head UPDATEs. The head validation (no PR, sha40, completes_head) is interleaved with the SQL. That is real duplication with more than 15 decision points. The `attach` 8-param half is refuted: its allow carries a documented reason at :157-160 ('the slot, the repository, the base and the head GitHub read: one attach').
- **Impact**: Each new slot field copies a block; the head-change validation (no PR, sha40, completed vs moved) is interleaved with SQL.
- **Refactor direction**: Extract `fn set_column(db,key,slot_no,col,value,now)` over a fixed enum of columns, and `move_head(db,&s,head,now)` for the head branch; refresh then reads as sequential `if let Some` steps. Group (repo, base, pr, head) of attach into a `Target`.
- **Severity & priority**: Medium · priority 45 · confidence 0.7
- **Status**: fixed (attach half refuted, untouched)

### `r2-complex-orch-9` — Deep nesting and long loop body with in-loop state machine

- **Category**: Appropriate complexity
- **Pattern**: Deep nesting and long loop body with in-loop state machine
- **Location**: crates/overlord/src/swarm/hung.rs:334-430 (async fn hung_idle)
- **Evidence**: ~91 logic lines, 17 decisions, 5 parameters, nesting up to 5 (for > let-else Some(episode) else > match restart > Err arm > run.notify). Loop body mixes pane inspection, health detection, episode removal, restart, and notification.
- **Verification**: In swarm/hung.rs:334-430, the `hung_idle` loop does pane filtering, health detection, episode removal, relaunch with a nested Ok/Err match and notification, nested up to five levels deep. Its two `Watched { name, pane, home }` map closures at 357-361 and 366-370 are identical. One part of the finding is overstated: tests/pools.rs:803-873 already drives `hung_idle` through a `HungOps` fake, so it is testable. A pure decide step would still separate the decision from the I/O.
- **Impact**: Each iteration's decision (healthy / restart / notify / wait) cannot be tested without the async ops trait and a Db mutex.
- **Refactor direction**: Extract a pure `fn decide(episode:Option<&HungEpisode>, state, status, clocks, now) -> Action {Skip, Recover, Restart, Notify}` and keep the loop as gather -> decide -> apply; build Watched via one `From<Session>` impl (the two map closures are identical).
- **Severity & priority**: Medium · priority 45 · confidence 0.7
- **Status**: fixed

### `r2-complex-rustlib-1` — High cyclomatic complexity: one match arm per wrapper program, mostly the same shape

- **Category**: Appropriate complexity
- **Pattern**: High cyclomatic complexity: one match arm per wrapper program, mostly the same shape
- **Location**: crates/overlord-core/src/guard/rules/programs.rs: fn extra_wrapper (l.804-~950)
- **Evidence**: ~142 code lines, ~50 decision points (match arms plus ifs), nesting depth 6. Most arms are `command(after_options(args, VALUES, skip))`; the rest are bespoke (taskset, parallel, runuser, chrt, sg, watchexec, direnv, mise/asdf). Inline value-flag lists (chrt, torsocks, runuser) sit next to named consts (PARALLEL_VALUES, NUMACTL_VALUES...).
- **Verification**: extra_wrapper (crates/overlord-core/src/guard/rules/programs.rs:804-946) is a ~140-line match of about 30 wrapper arms with roughly 45 decision points. The plain arms (systemd-run, unshare, nsenter, setpriv, cgexec, proxychains…) are all `command(after_options(args, LIST, skip))`. Some lists are inline (runuser 845-855, chrt 868-875, torsocks 883-892, chroot, dbus-run-session) and others are named consts (PARALLEL_VALUES 555, NUMACTL_VALUES 704…). CC well over 15, so a table for the plain arms is a real fix.
- **Impact**: Adding a wrapper means editing a 140-line function. The uniform arms cannot be tested apart from the bespoke ones, and the inline-versus-const mix hides the shared pattern.
- **Refactor direction**: Move the uniform wrappers into a table of (names, value-taking flags, leading positionals to skip) with a lookup before the match. Keep only the bespoke wrappers as small named functions. Same results.
- **Severity & priority**: Medium · priority 45 · confidence 0.8
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-complex-web-3` — Long function with type switch repeated in three places

- **Category**: Appropriate complexity
- **Pattern**: Long function with type switch repeated in three places
- **Location**: web/src/features/dock/DockTabs.tsx: DockTabs (lines 73-308) and the tab map callback (lines 144-250)
- **Evidence**: DockTabs is ~236 lines with est. CC 52. The tab `.map` callback alone is ~106 lines (CC ~33) and computes 8 derived locals (item, terminal, prompt, screen, status, ScreenIcon, builtin, label). Dispatch on tab kind (builtin/terminal/prompt/screen/item) is repeated in `isClosable`, `closeTab` (5-branch if/else chain) and the label `??` chain and the 5 icon conditionals in the JSX. `onKeyDown` is a 6-branch if/else chain with an early-return else.
- **Verification**: The tab-kind dispatch repeats within DockTabs.tsx: in isClosable (76-78), the closeTab if/else chain (87-108), the label ?? chain (154-159) and five per-kind icon conditionals (189-205), plus the nested item/channels ternary (201). onKeyDown (119-133) is a 6-branch chain. Round 1 marked arch-web-3 and complex-web-5 fixed, but this per-kind duplication is still present. A tabView(dock, tab) helper would preserve behaviour.
- **Impact**: Adding a tab kind means editing 4 places in one file, and a missed branch gives a tab with no icon or no close. The nested ternary `item === null ? null : item.channels[0] === undefined ? … : …` is hard to read.
- **Refactor direction**: Extract a `tabView(dock, tab)` that returns `{label, Icon, closable, close}` once per kind, and render a `<TabButton>` component from it. Make `onKeyDown` a key→target lookup. This preserves behaviour.
- **Severity & priority**: Medium · priority 45 · confidence 0.85
- **Status**: fixed

### `r2-complex-web-6` — Wide parameter list (15 props) in a long render function

- **Category**: Appropriate complexity
- **Pattern**: Wide parameter list (15 props) in a long render function
- **Location**: web/src/features/chat/Transcript.tsx: Transcript (lines 201-491)
- **Evidence**: ~291 lines, 15 destructured props (session, project, state, sent, resend, dismiss, empty, loading, details, asks, act, sends, history, loadEarlier), est. CC 38. The inline closures `anchored` and `sessionRow` branch on row.kind and entry.role (group / ask / card / …) inside the render function, and an AnimatePresence overlay lives in the same body.
- **Verification**: Transcript (web/src/features/chat/Transcript.tsx:202-491) destructures 14 props, not 15. It defines the anchored and sessionRow closures, which dispatch on row.kind and entry.role inside the render, and an AnimatePresence overlay sits in the same body. Round 1 deferred this as complex-web-4 only for the chat/** hold, which is now lifted. Medium for the long function and mixed concerns; useTranscriptModel already holds the data model, so lifting sessionRow into a component is a clean refactor.
- **Impact**: Adding a transcript row kind means editing a closure inside a 290-line component; the row dispatch cannot be unit-tested apart from the component.
- **Refactor direction**: Lift `sessionRow` into a `TranscriptRow` component (or a pure `rowNode(row, ctx)`) with a `ctx` object for session/project/act/outcomes. Group `history`/`loadEarlier` and `sent`/`resend`/`dismiss`/`sends` into two cohesive props.
- **Severity & priority**: Medium · priority 45 · confidence 0.8
- **Status**: fixed

### `r2-complex-web-10` — Column factory functions of 200+ lines with many cell renderers inline

- **Category**: Appropriate complexity
- **Pattern**: Column factory functions of 200+ lines with many cell renderers inline
- **Location**: web/src/features/roles/columns.tsx: roleColumns (77-292); web/src/features/processes/columns.tsx: processColumns (33-264); web/src/features/sessions/columns.tsx: panelColumns (350-565), StatusCell (268-339, CC 28); web/src/features/inbox/columns.tsx: todoColumns (111-311)
- **Evidence**: Each is a single function of 200-232 lines (est. CC 19-33) that defines every column and its cell JSX inline. StatusCell is 72 lines with est. CC 28 for one cell.
- **Verification**: Each factory is one long function: roleColumns in roles/columns.tsx:77-292, processColumns in processes/columns.tsx:33-264, panelColumns in sessions/columns.tsx:350-565 and todoColumns in inbox/columns.tsx:111-311. StatusCell (sessions/columns.tsx:268-339) has about 20 boolean or ternary branches. TitleCell and ProgressCell, both in sessions/columns.tsx, already show the named-cell pattern the finding proposes.
- **Impact**: A change to one column's cell means reading a 200-line array literal. Cells cannot be reused or tested alone.
- **Refactor direction**: Make each cell a named component (as TitleCell already is in sessions/columns.tsx) and keep the factory as a short list of column definitions. Split StatusCell by status group.
- **Severity & priority**: Medium · priority 45 · confidence 0.7
- **Status**: fixed

### `r2-arch-web-2` — Leftover re-export shims after round 1 moves (four 'this path stays for chat's imports' files)

- **Category**: Architecture coherence
- **Pattern**: Leftover re-export shims after round 1 moves (four 'this path stays for chat's imports' files)
- **Location**: web/src/features/shell/PageHeader.tsx:1-2; web/src/features/shell/strip.ts:1-2; web/src/features/files/links.tsx:1-2; web/src/features/notify/notify.ts:1-2; web/src/lib/utils.ts:1
- **Evidence**: Each of these files holds only `export * from ...`, and the first four carry the comment 'this path stays for chat's imports'. They were left behind because features/chat was off-limits in round 1, and chat is free now. Importers in production code: shell/PageHeader by chat/SessionChat.tsx:18 and chat/navigator/Navigator.tsx:24 (the other 15 importers use @/components/page/PageHeader); files/links by chat/Message.tsx:14; notify/notify by chat/Composer.tsx:34, chat/Queued.tsx:13 and chat/transcriptDepths.ts:2 (the other 23 importers use @/lib/notify); shell/strip by none at all; lib/utils (re-exports cn) by plugins/SandboxFrame.tsx:2 only, while every other file imports cn from "cn". Because of these shims, chat keeps chat->shell, chat->files and chat->notify feature edges, and the chat->shell edge is part of the chat<->shell cycle.
- **Verification**: Each shim is a one-line `export *` carrying the comment 'this path stays for chat's imports': shell/PageHeader.tsx:1-2, shell/strip.ts, files/links.tsx, notify/notify.ts. lib/utils.ts re-exports cn and is used only by plugins/SandboxFrame.tsx:2. grep finds the remaining importers only in chat (Composer:34, Queued:13, transcriptDepths:2, Message:14, SessionChat:18, Navigator:24, plus tests/stories), and shell/strip.ts has no importer at all. Shell imports chat back (Footer.tsx:45), so the chat<->shell cycle is real. This is a duplicate-path inconsistency with one dead file, so low, but the fix is cheap and has good leverage.
- **Impact**: Each moved symbol has two import paths. The shims keep feature-to-feature dependencies and cycles that the round 1 moves meant to remove, and one shim (shell/strip.ts) is dead.
- **Refactor direction**: Repoint the 7 chat importers and SandboxFrame.tsx to the real modules (@/components/page/PageHeader, @/components/fileLinks, @/lib/notify, "cn"), plus chat/Message.test.tsx, then delete all five shim files.
- **Severity & priority**: Low · priority 45 · confidence 0.9
- **Status**: fixed (lib/utils.ts kept)

### `r2-clarity-orch-2` — Magic strings: merge_train state literals inlined in SQL beside a TrainState enum

- **Category**: Code clarity
- **Pattern**: Magic strings: merge_train state literals inlined in SQL beside a TrainState enum
- **Location**: crates/overlord/src/merge/train.rs:631,1031,1052,1092,1107,1153-1154,1171,1265-1268,1292,1335,1385,1399-1400 (TrainState at 845-880)
- **Evidence**: TrainState::{Assembling,Live,Merged,Ended}::as_str and is_open exist, yet the SQL spells the states as literals 15 times; the open set `state IN ('assembling','live')` is repeated at 1031, 1292 and 1400. Round 1 fixed exactly this for slots (SlotState::LIVE_SQL, clarity-orch-2) but not for trains.
- **Verification**: TrainState::as_str and is_open are defined at merge/train.rs:858-880, yet the SQL spells the states as literals at lines 631, 1052, 1107, 1153-1154, 1171, 1265-1268, 1335, 1385 and 1399. The open set `state IN ('assembling','live')` repeats at 1031, 1292 and 1400, duplicating is_open. train.rs is not held; an OPEN_SQL constant can mirror SlotState::LIVE_SQL.
- **Impact**: The open-train definition lives in is_open and in three SQL strings that must be kept in sync by hand; a new state would be missed in some queries.
- **Refactor direction**: Add `TrainState::OPEN_SQL` (documented as the states is_open accepts) and bind state values via `TrainState::X.as_str()` parameters instead of literals, mirroring SlotState::LIVE_SQL.
- **Severity & priority**: Medium · priority 42 · confidence 0.8
- **Status**: fixed

### `r2-complex-daemon-7` — Long function mixing startup phases

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing startup phases
- **Location**: crates/overlord/src/lavish/runtime.rs:363-477 ensure
- **Evidence**: 115 lines, 17 branches, nesting 4: lock/closed check, crash-loop accounting, tool resolution in spawn_blocking, stale reap, free port, spawn, select on readiness vs exit, failure bookkeeping (kill, tail, accounting), success status write and the watcher spawn in one async fn.
- **Verification**: lavish/runtime.rs:363-477 `ensure` is a single async fn of about 115 lines with about 17 branches. It runs the closed check, the crash-loop refusal, tool resolution, reap, port, spawn, a readiness select, failure bookkeeping (kill, tail, accounting, Failing status) and success status plus the watcher spawn. The testability claim is overstated, because spawner and clock are injected, but extracting the failure branch (395-430) is a clean refactor.
- **Impact**: The failure branch (kill, tail capture, accounting.exited, message assembly) cannot be tested without a full spawner and clock.
- **Refactor direction**: Extract `refuse_if_crash_looping(&self)`, `start_child(&self, tools, port) -> Spawned` and `on_start_failed(&self, started, tail, alive, why) -> Error`.
- **Severity & priority**: Medium · priority 40 · confidence 0.7
- **Status**: fixed

### `r2-complex-orch-3` — Long validate-then-act function

- **Category**: Appropriate complexity
- **Pattern**: Long validate-then-act function
- **Location**: crates/overlord/src/cli/review.rs:59-190 (fn verdict)
- **Evidence**: ~129 logic lines, ~36 decisions; 10 locals pulled from args first, then 6 successive flag-combination refusals (full-review/approve/changes/severe/sha/note), then DB identity lookup, authorization `who` text, and the verdict recording in the same body.
- **Verification**: cli/review.rs:59-190 `verdict` pulls 10 args, runs 6 flag-combination refusals (full-review alone, approve==changes, severe without changes, sha40, changes without a note), then the reviewer/main lookup, the who/gate authorization, the self-review check, record_verdict and the best-effort notifications. That is more than 15 decision points with validation, authorization and recording in one body. Extracting the pure flag parse is behaviour-preserving.
- **Impact**: Flag-combination rules (a pure function of 6 inputs) are only testable through Ctx; the recording half is hidden after 60 lines of validation.
- **Refactor direction**: Extract `VerdictArgs::parse(&ctx) -> Result<Choice>` (enum FullReview{why} | Approve | Changes{severe,note}) holding all flag refusals; verdict becomes parse -> authorize -> record.
- **Severity & priority**: Medium · priority 40 · confidence 0.6
- **Status**: fixed

### `r2-complex-orch-5` — Too many parameters (12) plus long body

- **Category**: Appropriate complexity
- **Pattern**: Too many parameters (12) plus long body
- **Location**: crates/overlord/src/swarm/dispatch.rs:500-590 (async fn start); :386 (dispatch_to, 9 params); :307 (dispatch_assigned, 7 params)
- **Evidence**: `start` takes 12 params (s, exec, key, d, to, worktree, on_node, pane, notice, head, todos, handoff), ~82 logic lines, 27 decisions, annotated #[allow(clippy::too_many_arguments)]; dispatch_to (9 params, also allow'd) computes pane/notice/head then forwards 12 values straight into `start`. worktree/on_node/pane/notice/head/todos/handoff always travel together.
- **Verification**: swarm/dispatch.rs:499-500 `start` takes 12 params and dispatch.rs:385-386 `dispatch_to` takes 9, both under a bare #[allow(clippy::too_many_arguments)] with no reason. dispatch_to computes pane, notice and head, then forwards worktree, on_node, pane, notice, head, todos and handoff straight into start at :426. That is a data clump across two layers. Each function has a single call site, so 'every call site' is overstated, but bundling the clump into a Prepared struct is a safe refactor.
- **Impact**: A data clump passed through two layers; adding any dispatch fact edits both signatures and every call site; the lint is silenced rather than satisfied.
- **Refactor direction**: Introduce `struct Prepared<'a> { worktree, on_node, pane, notice, head, todos, handoff }` built in dispatch_to and passed to start as (s, exec, key, d, to, &prepared); remove the allow attributes.
- **Severity & priority**: Medium · priority 40 · confidence 0.7
- **Status**: fixed

### `r2-complex-rustlib-2` — Long dispatch function with many sequential guard stages

- **Category**: Appropriate complexity
- **Pattern**: Long dispatch function with many sequential guard stages
- **Location**: crates/overlord-core/src/guard/rules/dispatch.rs: fn dispatch (l.614-733)
- **Evidence**: ~119 code lines and ~34 decision points. About 20 early-return stages cover opaque heads, alias expansion, harness start, tool-commands-as-bash, builtins, writing programs, env/sudo assignments, HTTP, identity forging, git config, vault, xargs, wrappers, kill patterns, host reach, recording, text-runners, shells, interpreters and path/named program. The tool-command lookup alone is a 10-line nested Option chain inline.
- **Verification**: dispatch (crates/overlord-core/src/guard/rules/dispatch.rs:614-733) is about 120 lines with some 25 early-return `if` stages and an inline TOOL_COMMANDS/mcp__ lookup (637-645). It mixes policy refusals, recording (`record` at 645, 707) and program routing, and CC is far over 15. The order of the stages is a safety property, so splitting into ordered phase functions keeps behaviour only if the return order is kept exactly.
- **Impact**: The order of stages is a safety property, but it lives only in the line order of one long body, and each stage needs the whole Ctx to be tested. Unrelated concerns (policy checks, recording, program classification) are mixed at several abstraction levels.
- **Refactor direction**: Split into named phases that keep the order: `pre_checks` (alias, harness, tool-as-command), `policy_checks` (assign/http/identity/git config/vault/kill), `route` (shell/interpreter/path/named). Extract the tool-field lookup into `tool_fields_of(head, name)`. Keep the sequence of returns.
- **Severity & priority**: Medium · priority 40 · confidence 0.75
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-complex-web-8` — Long component with 13 hook calls and 13-field wide interface

- **Category**: Appropriate complexity
- **Pattern**: Long component with 13 hook calls and 13-field wide interface
- **Location**: web/src/features/chat/SessionChat.tsx: SessionChat (lines 40-321); web/src/features/chat/navigator/Contents.tsx: Contents (lines 75-286); web/src/features/chat/navigator/Navigator.tsx: Navigator (lines 146-330, 13 props)
- **Evidence**: SessionChat ~282 lines, 13 hook calls, est. CC 37; Contents ~212 lines, est. CC 35; Navigator ~185 lines with 13 props, and Minimap (lines 192-380) 189 lines with 12 props, est. CC 28. All four are large rendering functions with several branches on state.
- **Verification**: The sizes check out: SessionChat runs from SessionChat.tsx:40 to 321, with about 30 ternary or && branches in its JSX (lines 111-283). Contents runs from Contents.tsx:75 to 286, Navigator from Navigator.tsx:146 to 330, and Minimap from Minimap.tsx:192 to 380. The finding has two errors: Navigator takes 12 props, not 13, and Minimap is in Minimap.tsx, not Navigator.tsx. SessionChat already moves its state into useSessionChat (lines 52-84), so the problem left there is the branching JSX in the head, not state derivation.
- **Impact**: The chat feature's four biggest components each exceed 180 lines and are the files most likely to be edited for any chat change.
- **Refactor direction**: For each, extract the state-derivation into a hook and the repeated branch groups into sub-components, as for Composer.
- **Severity & priority**: Medium · priority 40 · confidence 0.6
- **Status**: fixed

### `r2-arch-daemon-2` — Leaky abstraction: the subjects (tickets) table read by raw SQL from ~25 files outside its store module

- **Category**: Architecture coherence
- **Pattern**: Leaky abstraction: the subjects (tickets) table read by raw SQL from ~25 files outside its store module
- **Location**: crates/overlord/src/pins.rs:865-870 (open tickets' slug/worktree); crates/overlord/src/memory/corpus.rs; crates/overlord/src/memory/index.rs; crates/overlord/src/processes/loop_.rs; crates/overlord/src/supervisor/stagnation.rs; crates/overlord/src/supervisor/tickets.rs; crates/overlord/src/telemetry/gauges.rs; crates/overlord/src/vigie/reconcile.rs; crates/overlord/src/watch429/ticket.rs; crates/overlord/src/watcher/{calibration,progress,store}.rs
- **Evidence**: `rg -l '(FROM|JOIN|UPDATE|INTO) subjects\b'` matches 34 non-test files, and only 3 of them are store/ (tickets.rs, task_links.rs, task_link_checks.rs). In this slice, 12 files in memory, pins, processes, supervisor, telemetry, vigie, watch429 and watcher query `subjects` directly. pins.rs:867, for example, inlines `SELECT slug, worktree FROM subjects WHERE workspace=? AND closed_ts IS NULL ORDER BY created_ts, slug`, which is the 'open tickets' notion that store::tickets already owns. The same applies to `sessions`: 30 files query it, among them upgrade/, reviewer/ x4, role_models.rs and doctor.rs.
- **Verification**: `closed_ts IS NULL` open-ticket predicates repeat in 20+ non-test files (pins.rs:867, supervisor/stagnation.rs:127, supervisor/tickets.rs:115/604, swarm/idle.rs:43, swarm/build_cache.rs:166, watch429/ticket.rs:145, etc.), with near-identical queries in two places (watch429/ticket.rs:145 equals ci_main/pass.rs:172; swarm/build_cache.rs:166 is close to api/files.rs:123). store/tickets.rs has only session-scoped helpers (open_of_session:443, ticket_open_slugs_of:341) and nothing workspace-wide, so the claim that 'store::tickets already owns open tickets' is overstated. Medium for duplication. Some duplicates are in held files (ci_main/pass.rs, api/files.rs), but the non-held callers can be migrated.
- **Impact**: The definition of an 'open ticket' (closed_ts IS NULL) and the subjects columns are repeated in each subsystem. A schema change or a change in what 'open' means is shotgun surgery across 10+ modules, with no compiler help.
- **Refactor direction**: Add read helpers to store::tickets (e.g. `open_tickets(db, key) -> Vec<(slug, worktree)>`) and store::sessions for the repeated shapes. Switch the daemon-slice callers to them one module at a time with the SQL unchanged. Tables stay owned by store/.
- **Severity & priority**: Medium · priority 38 · confidence 0.55
- **Status**: fixed (non-held callers)

### `r2-clarity-rustlib-2` — Misleading names: Option<Option<_>> tri-state that encodes JavaScript's undefined/null distinction

- **Category**: Code clarity
- **Pattern**: Misleading names: Option<Option<_>> tri-state that encodes JavaScript's undefined/null distinction
- **Location**: crates/overlord-core/src/guard/rules/dispatch.rs:523-533 expand_definition, 582-594 dispatch_unwrapped; guard/rules/gh.rs:91-96 aliased; guard/rules/programs.rs:501-503 unwrap, 804 extra_wrapper; guard/rules/context.rs:331-333 isolated (positional: Option<Option<Vec<String>>>)
- **Evidence**: Six functions return or take `Option<Option<_>>`, three under `#[expect(clippy::option_option, reason = "TS's three answers: no definition (\`undefined\`), one that passes (\`null\`), its verdict")]`. Callers must tell `Ok(None)` ('not an alias/wrapper, read it as a command') from `Ok(Some(None))` ('it is one, and it passes'), e.g. dispatch.rs:560-575 returns `Ok(None)` when no body and `Ok(Some(None))` after a body ran clean; dispatch.rs:595-600 does the same for `unwrap`. In `isolated`, `None` means 'inherit the parent's positional parameters' and `Some(None)` 'unknown'. The meaning of each layer lives only in a doc comment pointing at TS.
- **Verification**: The Option<Option<_>> layers carry different meanings in different functions. It appears in dispatch.rs:529/589 (expand_definition, dispatch_unwrapped), gh.rs:96 (aliased), programs.rs:503/804 (unwrap, extra_wrapper) and context.rs:333 (isolated, where None means inherit and Some(None) means unknown). Four #[expect(clippy::option_option)] attributes justify it by 'TS's three answers'. Callers have to decode the layers: dispatch.rs:595-600, gh.rs:81 `Some(Some(verdict))`, and isolated(ctx, Some(None)) at dispatch.rs:93, gh.rs:146 and git.rs:611. Nothing is broken today, so this is clarity friction rather than duplicated logic or a concern mix, and the rubric puts it at low. Named enums would be a behaviour-preserving fix.
- **Impact**: In the guard, swapping the two `None` layers silently changes whether a name is re-read as a plain command or treated as passed: a refusal path. The nested option forces every reader to decode the convention, and clippy's own lint had to be suppressed four times to keep it.
- **Refactor direction**: Replace each with a named enum, e.g. `enum Expansion { NotDefined, Ran(Option<Hit>) }`, `enum Unwrapped { NotAWrapper, RunsNothing, Runs(Vec<String>) }`, `enum PositionalOf { Inherit, Unknown, Set(Vec<String>) }`; match on variants at the call sites and drop the `#[expect(clippy::option_option)]` attributes. Behaviour unchanged.
- **Severity & priority**: Low · priority 38 · confidence 0.8
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-complex-daemon-2` — Long function, linear validation ladder with 6 params

- **Category**: Appropriate complexity
- **Pattern**: Long function, linear validation ladder with 6 params
- **Location**: crates/overlord/src/vigie/events.rs:177-251 receive
- **Evidence**: 75 lines, ~29 branch points, 6 parameters (db, notify, env, generation, now, wire); mixes webhook-key lookup, header presence, timestamp parsing, signature verify, JSON decode, duplicate detection, effect execution, and the race-lost re-read in a single body with 4 nested match levels at the end (remember -> Ok(None) -> known -> match). The same `503 the database is busy` mapping appears three times.
- **Verification**: vigie/events.rs:177-251 `receive` has about 22 branch points in one body, covering the key, header, timestamp, verify, decode, id/ts checks, dedupe, effect and remember stages, and the 503 'the database is busy' mapping is written three times (lines 232, 245, 249). Two parts of the finding are overstated: nesting is 2 levels, not 4, and the body is a flat guard-clause ladder. Extracting an `authenticate` step is still a clean, behaviour-preserving change, and vigie/events.rs is lifted.
- **Impact**: Authentication, parsing and idempotence are one unit, so each stage can only be tested through the full async call.
- **Refactor direction**: Extract `authenticate(env, now, wire) -> Result<(), Answer>` (key, headers, timestamp, verify) and `parse_event(wire, id)`; extract `settle_duplicate(db, event)` for the race branch; pass `db/notify/env/generation` as one deps struct.
- **Severity & priority**: Medium · priority 35 · confidence 0.6
- **Status**: fixed

### `r2-complex-rustlib-7` — Duplicated short-flag cluster decoding in two functions of the same file

- **Category**: Appropriate complexity
- **Pattern**: Duplicated short-flag cluster decoding in two functions of the same file
- **Location**: crates/overlord-core/src/guard/rules/git.rs: fn orchestrator_push (l.1058-1135, `plain_force` closure) vs fn parse_push_args (l.838-905, `SHORT_FLAGS` branch)
- **Evidence**: Both do `a.find('o')`, slice the cluster before `o`, and test `flags.contains('f')` to read a git push cluster. parse_push_args already computes `force` and returns it in PushArgs, while orchestrator_push re-scans `args` for `--force`, `--prune` and the cluster. Its own PushArgs destructure (all, del, tags, ...) skips `force` with `..`.
- **Verification**: The short-flag cluster decode (`find('o')`, slice, `contains('f')`) is written twice: parse_push_args (git.rs:892-900) and orchestrator_push's `plain_force` (git.rs:1077-1086), which re-scans the raw args. The spellings already differ: PushArgs.force also counts `--force-with-lease`/`--force-if-includes`, while plain_force counts only `--force`/`--prune`/`-f`, and plain_force also scans past `--` and option values. A separate `plain_force` field filled by one decode in parse_push_args removes the drift, but the existing git guard tests must pin the current spellings first.
- **Impact**: Two copies of the cluster rule can drift (e.g. a new force spelling like `--force-if-includes` is handled in parse_push_args and not in plain_force). orchestrator_push has ~23 decision points, ~78 lines and 4 params.
- **Refactor direction**: Give `PushArgs` a `plain_force`/`prune` field set in parse_push_args from the one cluster decode, and use it in orchestrator_push. Extract the cluster read into `push_cluster(a) -> (dry, del, force, takes_next)`. Behaviour must be checked against existing git guard tests first, since the two sets of spellings differ today.
- **Severity & priority**: Medium · priority 35 · confidence 0.7
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-arch-web-4` — Shared ask widgets owned by the home feature (home<->workspace cycle); re-report of round 1 arch-web-9, files now free

- **Category**: Architecture coherence
- **Pattern**: Shared ask widgets owned by the home feature (home<->workspace cycle); re-report of round 1 arch-web-9, files now free
- **Location**: web/src/features/home/NeedsBand.tsx; web/src/features/home/NeedsYou.tsx (AskRow); web/src/features/workspace/Alerts.tsx:22; web/src/features/chat/OwnerAsks.tsx:6-7; web/src/features/notify/Centre.tsx:11
- **Evidence**: workspace/Alerts.tsx imports NeedsBand from @/features/home/NeedsBand, while home/NeedsYou.tsx imports AskMain and sessionNames from @/features/workspace/Alerts and WorkspacePage from workspace/Page: a home<->workspace feature cycle. AskRow (defined in home/NeedsYou.tsx) is also imported by chat/OwnerAsks.tsx and notify/Centre.tsx, and NeedsBand by chat/OwnerAsks.tsx. Round 1 deferred this because features/asks and chat/OwnerAsks.tsx were held. Both are now lifted.
- **Verification**: workspace/Alerts.tsx:22 imports NeedsBand from home/NeedsBand, while home/NeedsYou.tsx:20-21 imports AskMain, sessionNames and WorkspacePage from workspace, which makes a home<->workspace cycle. AskRow (home/NeedsYou.tsx:38) is imported by chat/OwnerAsks.tsx:7 and notify/Centre.tsx:11, and NeedsBand by chat/OwnerAsks.tsx:6. The owning features (asks, chat) are free now.
- **Impact**: Three other features depend on the home page module for generic ask widgets, so a change to the home page layout ripples into chat, notify and workspace.
- **Refactor direction**: Move NeedsBand and AskRow (and AskMain/sessionNames if they are shared) into features/asks/ or components/panel/. Have home, workspace, chat and notify import them from there. No behaviour change.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `r2-clarity-orch-3` — Misleading / inconsistent names for train lookups (carrying vs own slot vs carried)

- **Category**: Code clarity
- **Pattern**: Misleading / inconsistent names for train lookups (carrying vs own slot vs carried)
- **Location**: crates/overlord/src/merge/train.rs:186-188 (carried_by_slot), 191-200 (carrying_slot_rows), 222-235 (carrying_slot), 238-248 (carrying, carried_by), 1016 (train_of_slot_no); used side by side in merge/slots/calls.rs:179-182 and swarm/waiting_on.rs:554-557
- **Evidence**: `carrying_slot(slot_no)` returns the train that CARRIES slot_no, while `train_of_slot_no(slot_no)` returns the train whose OWN slot is slot_no — same input type, same return type, names that do not say which relation; calls.rs:179/182 call both on the same `a`. `carrying_slot_rows` returns the slots being carried (not carrying ones). `carried_by_slot` returns the carrier's slot number with `t.slot_no.unwrap_or(0)`, a magic 0 for 'declared train without slot'; its only caller (waiting_on.rs:554) uses `.is_none()`, then re-queries `carrying_slot` on the next line. Pairs `members_of`/`members_of_train` and `carried_prs`/`carried_slots_of_train` differ only by key (repo+train_pr vs train_id), not by any name element saying so.
- **Verification**: The names are confirmed: carrying_slot (train.rs:222) and train_of_slot_no (train.rs:1016) take the same input and are called side by side at slots/calls.rs:179/182, while carrying_slot_rows (train.rs:191) returns the carried slots. carried_by_slot (train.rs:186-187) uses an `unwrap_or(0)` sentinel; its only caller is waiting_on.rs:554, which checks `.is_none()` and then queries carrying_slot again at line 557. This is unclear naming, which the rubric rates low. Renaming carrying_slot and train_of_slot_no touches held files (merge/pass.rs:341,430, train_pass.rs:266, cli/merge.rs:40,1137). Dropping carried_by_slot and renaming carrying_slot_rows (used only in status.rs and waiting_on.rs) can be done now.
- **Impact**: A reader cannot tell from the call site whether a slot is the train's own or a passenger, which is the central distinction of merge trains; swapping carrying_slot and train_of_slot_no compiles and changes which dependencies are waived.
- **Refactor direction**: Name the relation explicitly: `train_carrying_slot`, `train_owning_slot`, `carried_slots` (for carrying_slot_rows), `members_of_train_pr`/`members_of_train_id`; make carried_by_slot return `Option<Option<i64>>` or drop it for `carrying_slot(..).is_none()` so the 0 sentinel disappears.
- **Severity & priority**: Low · priority 35 · confidence 0.8
- **Status**: partly fixed: carrying_slot / train_of_slot_no renames deferred: github-app-overlordd

### `r2-dead-web-1` — Unused parameter carrying a dead branch and helper (option no caller passes)

- **Category**: Dead code
- **Pattern**: Unused parameter carrying a dead branch and helper (option no caller passes)
- **Location**: web/src/features/table/useDataTable.tsx: useDataTable option `subRows` (lines 44, 115, 143, 177, 198-200); packages/core/src/table/filters.ts: flattenRows (lines 88-91)
- **Evidence**: rg -n 'subRows' across web/src and packages finds the option only in its own declaration, doc and two branches in useDataTable.tsx (177: `subRows === undefined ? rows : flattenRows(rows, subRows)`; 198-200: `filterFromLeafRows: true, getSubRows`). None of the five callers (InboxPage, ProcessesPage, RolesPage, SchedulesPage, TicketsPage), nor any test or story, passes `subRows`. flattenRows in packages/core/src/table/filters.ts has no other caller and no test (rg 'flattenRows' hits only filters.ts and useDataTable.tsx).
- **Verification**: `subRows` appears only in web/src/features/table/useDataTable.tsx (lines 44, 115, 143, 177, 198-200); no page, test or story under web/src passes it. `flattenRows` (packages/core/src/table/filters.ts:87-91) has no caller besides useDataTable.tsx:177. This is one unused option with its dead branches, so it rates low under the rubric, not medium. The `row.subRows.length` render at rows.tsx:89 is also never reached.
- **Impact**: The table's public options advertise row nesting (and its doc at line 44 describes it) that no page uses; the `subRows === undefined` branches and the recursive flattenRows helper are never exercised, so a reader must reason about leaf-row filtering that never happens.
- **Refactor direction**: Remove the `subRows` option, its doc sentence, both conditional branches (keep the `rows` path and drop the filterFromLeafRows/getSubRows spread), and delete flattenRows from packages/core/src/table/filters.ts. Re-add when a page actually nests rows.
- **Severity & priority**: Low · priority 35 · confidence 0.85
- **Status**: fixed

### `r2-react-arch-1` — Rule 18: an SPA route has no loader, so its reads start on mount and preload-on-intent never warms them

- **Category**: react-architecture
- **Pattern**: Rule 18: an SPA route has no loader, so its reads start on mount and preload-on-intent never warms them
- **Location**: web/src/routes/_authed/sessions.$name.tsx:4-12 (Route, Chat)
- **Evidence**: The session chat route's createFileRoute options hold only `component: Chat`, with no loaderDeps and no loader. Its page reads `useQuery(sessionStatusQuery(session, project))` and `useQuery(snapshotQuery(project))` (packages/core/src/chat/useSessionChat.ts:54,68) only once SessionChat mounts. main.tsx sets `defaultPreload: "intent"` and comments 'A link starts its page's reads on hover or focus, so a click finds them under way'. Every other panel route warms its queries in a loader: index.tsx:37 prefetchHome, inbox.tsx:36 prefetchInbox, memory/roles/schedules/tasks prefetchQuery(snapshotQuery), processes prefetchQuery(processesQuery).
- **Verification**: web/src/routes/_authed/sessions.$name.tsx:4-6 declares only `component: Chat`, with no loaderDeps and no loader. useSessionChat.ts:54 reads sessionStatusQuery only after mount, even though main.tsx:41-42 sets defaultPreload "intent" and memory/roles/schedules/tasks/inbox/index/processes all have loaders. The snapshot half of the claim is weaker: __root.tsx:27-31 notes the shell polls the snapshot, so only the status read is really left un-warmed. The real gap is a perf/consistency one, not a failure, so it rates low by the rubric.
- **Impact**: The most-visited page, a session's chat, is the one route where hovering a session link does nothing. The status read only starts after the component mounts, a navigation waterfall the rest of the panel avoids. The route also breaks the app's own one-convention rule for route data.
- **Refactor direction**: Add `loaderDeps: ({ search }) => ({ project: search.project })` and a loader that does `void context.queryClient.prefetchQuery(sessionStatusQuery(params.name, deps.project))` and the snapshot query. Reuse the factories useSessionChat already reads, so the loader and the component cannot diverge (rule 3's counter-signal). The prefetch is not awaited, matching the sibling routes.
- **Severity & priority**: Low · priority 35 · confidence 0.8
- **Status**: fixed

### `r2-complex-orch-10` — Streaming parser with ~28 sequential guards

- **Category**: Appropriate complexity
- **Pattern**: Streaming parser with ~28 sequential guards
- **Location**: crates/overlord/src/rpc/frames.rs:84-160 (FrameDecoder::push)
- **Evidence**: ~76 logic lines, 28 decision points, 17 separate `return self.fail(...)` exits; one body handles line parsing, protocol gating, chunk metadata bounds (8-way || chain), base64 decode, sequence continuity, and final UTF-8/JSON reassembly.
- **Verification**: In rpc/frames.rs:84-160, `FrameDecoder::push` has about 17 `self.fail` exits plus a 7-term `||` bounds check at 111-118 and a 4-term sequence check at 128-131, so its cyclomatic complexity is far above 15. The rubric therefore makes it medium, although the guards are flat and individually clear, so the real maintenance cost is modest. Extracting a chunk-metadata check and a finish step would preserve behaviour.
- **Impact**: Chunk-sequence logic is only exercisable through whole lines; the 8-term bounds condition is unnamed.
- **Refactor direction**: Extract `fn valid_chunk_meta(&ChunkFrame) -> bool`, `fn continue_pending(&mut self, chunk) -> Result<Pending>` and `fn finish(pending) -> Result<Map>`; push becomes classify -> accumulate -> finish.
- **Severity & priority**: Medium · priority 30 · confidence 0.55
- **Status**: fixed

### `r2-complex-rustlib-3` — Very long function and deep nesting; per-program arms with inline option tables

- **Category**: Appropriate complexity
- **Pattern**: Very long function and deep nesting; per-program arms with inline option tables
- **Location**: crates/overlord-core/src/guard/rules/programs.rs: fn written_operands (l.151-270)
- **Evidence**: ~119 code lines, ~22 decision points, nesting depth 5. Inline closures (`operands`, `long_or_short`) and a 20-entry rsync option array are in the body. The nested `match name` inside the `cp|install|rsync|ln` arm picks the value-flag list.
- **Verification**: written_operands (programs.rs:151-~265) is about 115 lines. It holds the inline closures `operands`/`long_or_short`, a nested `match name` picking 20-entry rsync and 9-entry install value lists (168-204), and per-program arms. CC is around 20. Hoisting the lists to consts and the arms to functions is behaviour-preserving, but the leverage is moderate.
- **Impact**: Each program's rules cannot be read or tested apart from the others. The rsync/install value lists bury the logic.
- **Refactor direction**: Hoist `long_or_short` to a module function and the per-program value-flag lists to consts. Split curl/wget/cp-family/chmod arms into small functions that the match calls.
- **Severity & priority**: Medium · priority 30 · confidence 0.65
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-complex-rustlib-5` — Long function mixing diff algorithm and row construction; deep nesting

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing diff algorithm and row construction; deep nesting
- **Location**: crates/overlord-core/src/prompt_layer.rs: fn delta (l.360-460)
- **Evidence**: ~101 code lines, ~22 decision points, nesting depth 6. One body computes the shipped index map, the longest-increasing kept set, the workspace tail (a `while let ... && ... && ...` chain of 4 conditions at l.~385), builds a RuleLayer per target rule with a 4-way `||` emptiness test, then appends deactivated rows and sorts.
- **Verification**: delta (prompt_layer.rs:360-~456) is about 100 lines. In one body it computes the index map, the kept set, a 4-condition `while let` tail loop (383-394) and the per-rule rows with a 4-way emptiness test (418-421), then the deactivated rows and the sort. CC is around 18. Extracting tail_start and the row builders is behaviour-preserving, and the `apply(delta)==target` contract allows unit tests.
- **Impact**: The ordering algorithm (kept/tail) cannot be tested apart from the row building. The tail loop condition is hard to read.
- **Refactor direction**: Extract `tail_start(target, at, after_kept) -> usize`, `repo_row(r, s, place, shipped)` and `workspace_row(r, place)`, and `dropped_rows(shipped, target)`. Name the 4-way emptiness test (`RuleLayer::is_noop`).
- **Severity & priority**: Medium · priority 30 · confidence 0.65
- **Status**: fixed

### `r2-arch-orch-3` — Misplaced responsibility / intra-module cycle introduced by the slots split

- **Category**: Architecture coherence
- **Pattern**: Misplaced responsibility / intra-module cycle introduced by the slots split
- **Location**: crates/overlord/src/merge/slots/rows.rs:3 (use super::transitions::live_or_refused), move_live_slots:355-401, event:446-481 (crate::daemon::events::publish at 478)
- **Evidence**: slots/mod.rs documents rows as 'merge_event is the slots' log ([rows])' i.e. the row/SQL layer, and transitions.rs/settle.rs/calls.rs/views.rs all depend on rows. Yet rows.rs imports transitions::live_or_refused for move_live_slots, a lifecycle transition that logs HOLDER_MOVED and moves train drivers via crate::merge::train::move_driver_in, creating a rows<->transitions cycle and making the bottom layer depend on merge::train and daemon::events.
- **Verification**: rows.rs:3 imports super::transitions::live_or_refused for move_live_slots (rows.rs:355-401), which also calls crate::merge::train::move_driver_in, while transitions.rs:3 imports from rows: rows and transitions depend on each other. Moving move_live_slots and MovedSlot to transitions.rs works because slots_where is pub(super) (rows.rs:262), and the slots/mod.rs re-exports keep callers unchanged.
- **Impact**: The row layer cannot be read or changed without the transition and train layers; the new submodule boundaries do not hold for the one function that moves slots between sessions.
- **Refactor direction**: Move move_live_slots and MovedSlot to slots/transitions.rs (they are a transition); rows.rs then has no super::transitions import. Keep the re-exports in slots/mod.rs so store/tickets.rs callers are unchanged.
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: fixed

### `r2-arch-web-5` — Bidirectional feature coupling chat<->artifacts; re-report of round 1 arch-web-11, chat now free

- **Category**: Architecture coherence
- **Pattern**: Bidirectional feature coupling chat<->artifacts; re-report of round 1 arch-web-11, chat now free
- **Location**: web/src/features/artifacts/ArtifactCite.tsx (imports chat/CommentField, chat/CiteSelection); web/src/features/artifacts/ArtifactPanel.tsx (imports chat/composerFocus); web/src/features/chat/Cited.tsx (imports artifacts/opener)
- **Evidence**: Import graph: artifacts -> chat has 3 edges (CommentField, CiteSelection, composerFocus) and chat -> artifacts has 1 edge (Cited.tsx -> artifacts/opener.ts). Round 1 deferred this because of the sec-api-trust hold on features/chat/**, which is now lifted.
- **Verification**: artifacts/ArtifactCite.tsx:6-7 imports chat/CiteSelection and chat/CommentField, and ArtifactPanel.tsx:22 imports chat/composerFocus. In the other direction, chat/Cited.tsx:18 imports artifacts/opener, so the two features depend on each other. chat is no longer held.
- **Impact**: Artifacts and chat cannot change independently: the citation UI primitives belong to neither feature cleanly.
- **Refactor direction**: Move the citation primitives (CommentField, CiteSelection, composerFocus) into a shared cite module (e.g. features/cite/ or components/cite/) that both chat and artifacts import, or invert the dependency by passing them to artifacts through the cite-channel context.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r2-arch-web-6` — Feature-level cycle: a chat dialog owned by chat but drawn by usage, and usage's gauge drawn by chat

- **Category**: Architecture coherence
- **Pattern**: Feature-level cycle: a chat dialog owned by chat but drawn by usage, and usage's gauge drawn by chat
- **Location**: web/src/features/usage/ContextMeter.tsx:7,81; web/src/features/chat/Composer.tsx:36,39,581
- **Evidence**: chat/Composer.tsx imports ContextGauge from @/features/usage/ContextMeter, while usage/ContextMeter.tsx imports CompactDialog from @/features/chat/CompactDialog (40 lines) and renders it at line 81. Composer renders CompactDialog itself too (581). shell/StatusStrip.tsx also renders ContextMeter. The result is a chat<->usage cycle.
- **Verification**: usage/ContextMeter.tsx:7 imports chat/CompactDialog and renders it at :81, while chat/Composer.tsx:36 imports ContextGauge from usage/ContextMeter and also renders CompactDialog itself (:39, :581). This is a chat<->usage cycle.
- **Impact**: The compaction flow is split across two features that import each other, so a change to compaction touches both.
- **Refactor direction**: Make the compaction affordance one unit: move CompactDialog next to ContextMeter/ContextGauge (a features/usage/compact module, or a shared context-meter module) so chat depends on usage only, or have ContextMeter take the dialog as a prop or slot.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r2-arch-web-7` — Shared UI primitive owned by a feature (settings Callout), creating auth<->settings and settings<->theme cycles

- **Category**: Architecture coherence
- **Pattern**: Shared UI primitive owned by a feature (settings Callout), creating auth<->settings and settings<->theme cycles
- **Location**: web/src/features/settings/Callout.tsx (export Callout, line 16); importers web/src/features/auth/PasskeysSection.tsx, web/src/features/theme/ThemeSection.tsx
- **Evidence**: Callout has 20 importers. auth/PasskeysSection.tsx and theme/ThemeSection.tsx import it from features/settings, while settings/SettingsPage.tsx imports auth/PasskeysSection and theme/ThemeSection. The result is two feature cycles (auth<->settings, settings<->theme) whose only reverse edge is this primitive.
- **Verification**: Callout has 20 importers, but 18 of them are inside features/settings. The only outside importers are auth/PasskeysSection.tsx:8 and theme/ThemeSection.tsx:23, while settings/SettingsPage.tsx:31,34 imports both of those sections. That gives auth<->settings and settings<->theme cycles. The finding's '20 importers' figure is technically accurate.
- **Impact**: These are cycles at the feature level, and a generic callout is located by its first user rather than its role. This is the same class of problem round 1 fixed for PageHeader.
- **Refactor direction**: Move Callout to components/panel/ (or components/ui/) and update the importers.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r2-clarity-daemon-2` — Magic strings: telemetry attribute keys typed as literals at each emit site, separate from the ATTR_KEYS allowlist

- **Category**: Code clarity
- **Pattern**: Magic strings: telemetry attribute keys typed as literals at each emit site, separate from the ATTR_KEYS allowlist
- **Location**: crates/overlord/src/telemetry/attributes.rs:8-37 (ATTR_KEYS); emitters in telemetry/gauges.rs:56-79, telemetry/pass.rs:108-122, jobs/queue.rs:147-175, supervisor/incidents.rs:161
- **Evidence**: ATTR_KEYS lists 26 keys as a string array. Each emitter repeats the literal instead of referring to it: "overlord.workspace" appears in gauges.rs:56, gauges.rs:79, pass.rs:110 and queue.rs:156; "overlord.job.outcome" twice in queue.rs (164, 172); "overlord.job.type" twice (149, 175); "overlord.merge.outcome" twice in pass.rs (108, 122). The link between an emitted key and the allowlist exists only as string equality checked by the privacy test.
- **Verification**: telemetry/attributes.rs:8-37 is a plain string array, and the emit sites repeat the literals: "overlord.workspace" at gauges.rs:56,79, pass.rs:110 and jobs/queue.rs:156; "overlord.job.outcome" at queue.rs:164,172; "overlord.merge.outcome" at pass.rs:108,122. The duplication is of string keys, not of logic, and the privacy test enforces the allowlist, so a typo cannot ship unnoticed. That makes it low (magic strings / minor inconsistency), not medium.
- **Impact**: A typo or rename at an emit site compiles and is only caught, if at all, by the privacy test at run time; a reader cannot jump from an emit site to the allowlist entry or find every user of a key.
- **Refactor direction**: Declare one `pub const` per key in attributes.rs (e.g. WORKSPACE, JOB_OUTCOME, MERGE_OUTCOME), build ATTR_KEYS from those constants, and use the constants at every emit site. Exported key strings are unchanged.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: fixed

### `r2-clarity-orch-4` — Inconsistent terminology: round-1 rename aliases keep two names per function

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: round-1 rename aliases keep two names per function
- **Location**: crates/overlord/src/swarm/worktree.rs:343 (`pub use ticket_branch as subject_branch, ticket_worktree as subject_worktree`), swarm/dispatch.rs:26,320 (still calls subject_worktree); merge/train.rs:1124-1125 (`ensure_train_for_slot as train_for_slot`); merge/slots/mod.rs:39-42 (`ticket_slug_of as slug_of_ticket`)
- **Evidence**: Each concept has two live names. swarm/dispatch.rs is not held by any ticket yet still imports the old alias `subject_worktree`. The other aliases exist only for cli/merge.rs:78,386,1146 and swarm/pr_facts.rs:33,162 (held). Additionally `ensure_train_of_slot` (no transaction) vs `ensure_train_for_slot` (own transaction) differ only by the preposition of/for.
- **Verification**: swarm/worktree.rs:343 aliases subject_branch and subject_worktree, merge/train.rs:1125 aliases train_for_slot, and slots/mod.rs:41 aliases slug_of_ticket. swarm/dispatch.rs:26 and :320 still use subject_worktree and are not held, so that part can be switched to ticket_worktree now. The remaining alias callers are in held cli/merge.rs:78,386,1146 and swarm/pr_facts.rs:33,162, so removing the aliases is deferred to github-app-overlordd. ensure_train_of_slot (line 1073) and ensure_train_for_slot (line 1120) differ only by of/for, though the transaction is documented at 1119.
- **Impact**: Searching for a function's callers needs both names; the of/for pair invites calling the non-transactional variant outside a transaction.
- **Refactor direction**: Now: switch swarm/dispatch.rs to ticket_worktree. When cli/merge.rs and swarm/pr_facts.rs are free, migrate them and delete the aliases; rename ensure_train_for_slot to e.g. `ensure_train_of_slot_tx` so the transaction is in the name.
- **Severity & priority**: Low · priority 30 · confidence 0.9
- **Status**: partly fixed: the subject_branch alias stays for cli/merge.rs and swarm/pr_facts.rs (held, github-app-overlordd); merge/train.rs and slots/mod.rs aliases belong to another package

### `r2-clarity-rustlib-1` — Misleading names: item docs that define guard items by their removed TypeScript ancestor (round-1 clarity-rustlib-3 still present in guard/**, now lifted)

- **Category**: Code clarity
- **Pattern**: Misleading names: item docs that define guard items by their removed TypeScript ancestor (round-1 clarity-rustlib-3 still present in guard/**, now lifted)
- **Location**: crates/overlord-core/src/guard/mod.rs:13-16,303,314 (module doc 'Left out…', Positional/emptyDefs refs); guard/rules/context.rs:4-10,47,150-155,169,242,272,284; guard/rules/dispatch.rs:4-5,408,523-527,582-587; guard/rules/programs.rs:4,501-502; guard/rules/http.rs:4-5,600,660,756; guard/rules/gh.rs:4,91-94; guard/rules/git.rs:4; guard/rules/tools.rs:3-4; guard/rules/overlord.rs:4; guard/builds.rs:5-6,69; guard/path.rs:1-2; guard/told.rs:4; also ids.rs:9,16,48; errors.rs:30,43; main_only.rs:9; clock.rs:4; overlord-db/src/lib.rs:1-2
- **Evidence**: About 60 non-test mentions of TS/`undefined`/`null`/'Left out (removed with the pipeline)' in the slice; ~45 are in guard/**. Examples: context.rs:272 `/// TS \`copyDefs\`: a copy whose maps and positional cell are its own.`, context.rs:284 `/// TS \`replaceDefs\`…`, context.rs:169 `/// TS \`copyDefs\` of a plain \`Defs\``, builds.rs:69 `/// Whether \`name\` is in \`table\` (TS \`table[name] === true\`).`, guard/mod.rs:13-16 lists removed rules and probe methods (`pipeline-push`, `GuardGate`, `sessionRole`, `Who.key`). No TS source exists in the repo (rg --files finds no src/guard/*.ts). Round 1 marked clarity-rustlib-3 'partly fixed: every stale doc outside exec.rs', but guard/** was held then and is lifted now; the defect remains there and in ids.rs/errors.rs/clock.rs/main_only.rs/overlord-db lib.rs:1 ('instead of TS's 103 migrations').
- **Verification**: These docs are still there. context.rs:272 says 'TS `copyDefs`' and :284 says 'TS `replaceDefs`', builds.rs:69 has 'TS `table[name] === true`', guard/mod.rs:13-16 has the 'Left out (removed with the pipeline…)' paragraph, and similar text sits in path.rs:1-2, told.rs:4, ids.rs:9,16,48, errors.rs:30,43, main_only.rs:9, clock.rs:4 and overlord-db/src/lib.rs:1. These are stale-doc comments, which the rubric puts at low. Port notes that record a deliberate deviation (code.rs:4 on byte vs UTF-16 offsets, programs.rs:4) and the test-oracle comments should stay.
- **Impact**: The guard is the security-relevant command checker; a reader (agent) is told what an item corresponds to in code that no longer exists, plus lists of things that were removed, instead of the item's present contract. That slows review of refusal logic and invites agents to search for nonexistent TS files.
- **Refactor direction**: Comment-only change: rewrite each doc to state the present contract (e.g. `copy_defs`: 'A copy whose maps and positional cell are its own'), drop the 'Left out (removed with …)' history paragraphs, and keep TS mentions only where they pin a byte-compatible output format (json.rs, compare.rs, pyfloat.rs, redact.rs).
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-clarity-web-5` — Magic numbers: time-unit constants redeclared per file

- **Category**: Code clarity
- **Pattern**: Magic numbers: time-unit constants redeclared per file
- **Location**: web/src/features/settings/VaultPane.tsx:45-46 (MINUTE_MS, HOUR_MINUTES); web/src/features/usage/UsageForecast.tsx:15-16 (HOUR_MS, DAY_MS); packages/core/src/time.ts:106,122 (private WEEK_MS, SECOND_MS)
- **Evidence**: packages/core/src/time.ts is the shared time module but exports no unit constants, so web files declare their own: VaultPane MINUTE_MS = 60_000, UsageForecast HOUR_MS = 3_600_000 and DAY_MS = 24 * HOUR_MS. The same values are declared again in core (noteView.ts, todoAge.ts DAY_MS = 86_400_000, rows.ts, cron.ts DAY_MS = 24*60*60*1000, useCronEditor.ts MINUTE_MS, forecast.ts, forecastReading.ts, mimic-status.ts HOUR_MS): 13 private declarations in three spellings.
- **Verification**: Time-unit constants are declared privately in many files with mixed spellings: VaultPane.tsx:45-46, UsageForecast.tsx:15-16, core time.ts:106 and :122 (not exported), noteView.ts:13-14, todoAge.ts:12, rows.ts:74, cron.ts:177, useCronEditor.ts:22, forecast.ts:12-13, forecastReading.ts:5 and mimic-status.ts:9. The values are identical, and none of these files is held.
- **Impact**: Each file names the unit afresh with a different literal form, so a reader must check each to trust it, and no search finds every place that converts units.
- **Refactor direction**: Export SECOND_MS, MINUTE_MS, HOUR_MS, DAY_MS, WEEK_MS from @overlord/core/time and import them in VaultPane.tsx and UsageForecast.tsx (and the core files). Values identical.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: partly fixed: usage/mimic-status.ts left (vendored)

### `r2-complex-daemon-9` — Long function with repeated early-return finish closure

- **Category**: Appropriate complexity
- **Pattern**: Long function with repeated early-return finish closure
- **Location**: crates/overlord/src/sweeper/pass.rs:103-182 sweeper_pass
- **Evidence**: 80 lines, 22 branches; a `finish` closure captures d/told and is called from 4 exits with its own conditional record_run rule (`run.outcome != Skipped || !told.pins.is_empty() || run.detail != "off"`), the same `raise_failure(d,&run)?; return Ok(run)` ladder appears in the notice-failure branch and the enabled/off shortcut bypasses `finish` entirely.
- **Verification**: sweeper_pass (sweeper/pass.rs:103-182) has a `finish` closure whose record condition at line 137 includes `run.detail != "off"`. That term is always true inside finish, because the "off" skip returns early at line 117 before finish exists, so it is a dead string comparison that misleads the reader. The notice-failure branch (lines 165-171) also bypasses finish and records through raise_failure (line 240). The finding holds; extracting a typed should_record function would preserve behaviour.
- **Impact**: Whether a run is recorded depends on a four-term predicate hidden in a closure; the 'off' special-case is coded by comparing a detail string.
- **Refactor direction**: Return a typed `Outcome::Off` and decide recording in one function `should_record(run, told)`; split into `plan(d) -> Plan` and `deliver(d, plan)`.
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: fixed

### `r2-dead-orch-2` — Unused parameters: a role-file slot that is None at every production call site

- **Category**: Dead code
- **Pattern**: Unused parameters: a role-file slot that is None at every production call site
- **Location**: crates/overlord/src/swarm/brief_notice.rs BriefFiles.profile (l.15-21), PreviousFiles.profile (l.24-28), map_of(profile) (l.94-104), rewrite_noticed (l.126-136); crates/overlord/src/swarm/rebrief.rs l.126-145, 184-203, 238-256, 388-392
- **Evidence**: The struct doc reads: 'a role session's procedure (none under the light ticket model, kept for the notice's shape)'. All three rewrite_noticed calls in rebrief.rs pass `PreviousFiles { profile: None, .. }` and return `BriefFiles { profile: None, .. }` (6 literals). All 4 direct map_of calls (rebrief.rs:388 x2, 391, 392) pass `None` as the profile argument. Only the inline tests in brief_notice.rs (l.334-345) set the field. rewrite_noticed still reads both files (`content_of(previous.profile)`, `content_of(files.profile...)`) and writes `files.profile` into brief_notices.profile, which is always NULL on new rows.
- **Verification**: All three rewrite_noticed calls in rebrief.rs set `profile: None` in both PreviousFiles and BriefFiles (l.128/144, 186/202, 240/255). Every map_of call passes None as the profile (l.388, 391, 392). Only the inline tests in brief_notice.rs:327-345 set the field. The doc at brief_notice.rs:15-16 admits the field is kept only 'for the notice's shape', but that is a leftover, not a load-bearing design choice. This is a dead concept rather than duplication, so it rates low, not medium.
- **Impact**: Two struct fields, one function parameter and an INSERT column are threaded through 10 call sites for a concept the code says no longer exists. A reader has to work out that the role frame in map_of ('role') can never be filled.
- **Refactor direction**: Remove BriefFiles.profile and PreviousFiles.profile, or collapse each struct to the brief path. Reduce map_of to `map_of(brief)`, and have rewrite_noticed insert NULL for the column. Keep notice_text's row.profile branch only for rows written by older releases, or drop it after a migration clears the column.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: fixed

### `r2-design-daemon-2` — Speculative Feature (YAGNI): a trait, an implementation and a tools mode with no consumer

- **Category**: Design principle adherence
- **Pattern**: Speculative Feature (YAGNI): a trait, an implementation and a tools mode with no consumer
- **Location**: crates/overlord/src/model/mod.rs:118-155 (McpRun, OmpMcp), 65-80 (Tools::McpOnly, MCP_SYSTEM, MCP_OVERLAY), 88-116 omp_args McpOnly branch, 160-200 run_omp overlay branch; module doc lines 2-4
- **Evidence**: `McpRun` has exactly one implementation, `OmpMcp`, and rg finds no other reference to either one in the workspace. Its doc says "Tests pass a fake", yet no test implements it. The module doc names its purpose as "for a calendar order", and no calendar-order code exists. `Tools::McpOnly`, `MCP_SYSTEM`, `MCP_OVERLAY`, the overlay temp file in `run_omp`, and the `--mcp-config` branch of `omp_args` are reached only through `OmpMcp` or the module's own tests (lines 266 and 427).
- **Verification**: In model/mod.rs:118-155, rg finds `McpRun` and `OmpMcp` only in their own file, and no test implements `McpRun` despite the doc. `Tools::McpOnly`, MCP_SYSTEM/MCP_OVERLAY (65-80), the overlay branch at 172-180 and the `OMP_MCP_STARTUP_TIMEOUT_MS` branch are reached only through `OmpMcp` or the module's own tests. A 'calendar-order' prompt id exists in vigie/merge.rs:29, but no code calls this MCP run path. This is unused code with no runtime impact.
- **Impact**: Every one-shot model call (titles, scout scans, reply drafts, footprint) goes through `omp_args`/`run_omp`, and both carry a `Tools` parameter and overlay handling that only this unused path needs. Readers and future edits have to keep a second run mode working that nothing calls.
- **Refactor direction**: Delete `McpRun` and `OmpMcp` together with the `Tools::McpOnly` path (`MCP_SYSTEM`, `MCP_OVERLAY`, the overlay file, and the `Tools` parameter of `omp_args`/`run_omp`), plus the tests that cover only that path. Bring it back when a calendar-order caller exists.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r2-design-orch-2` — Duplicated logic (DRY): ladder rule re-encoded as a string literal outside the ladder module

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): ladder rule re-encoded as a string literal outside the ladder module
- **Location**: crates/overlord/src/merge/admin_grants.rs Grant::covers (L52) and grant (L195)
- **Evidence**: merge/ladder.rs states it owns 'the levels, what each does' and exports `spent_by_use(level)` (`level == "ask-every-time"`), which push_grants.rs:331 uses. admin_grants.rs instead compares `self.level != "ask-every-time"` (L52) and `if level == "ask-every-time" { pr } else { 0 }` (L195) directly, so the one-shot rule for the lowest asking level lives in ladder.rs and again as literals in admin_grants.rs. Levels themselves are strings matched by literal in ladder.rs (L60-63, L83) plus the LADDER_LEVELS array in config/stored.rs:182.
- **Verification**: admin_grants.rs:52 (`self.level != "ask-every-time"`) and :195 (`if level == "ask-every-time" { pr } else { 0 }`) write the single-use rule as string literals. ladder.rs:82-84 already exports `spent_by_use` for that rule, and push_grants uses it. It is a minor inconsistency with no failure today.
- **Impact**: Renaming or adding an asking level means hunting literals in ladder.rs, admin_grants.rs and config/stored.rs; a typo in one literal compiles and silently changes who may merge with --admin.
- **Refactor direction**: Expose the per-use semantics from ladder.rs (e.g. `ladder::single_use(level)` or a `Level` enum parsed once from the stored string) and use it in admin_grants.rs L52 and L195 instead of the literal.
- **Severity & priority**: Low · priority 30 · confidence 0.85
- **Status**: fixed

### `r2-design-web-3` — Duplicated logic (DRY): postFailure re-implemented inline

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): postFailure re-implemented inline
- **Location**: web/src/lib/notify.ts:59-65 postFailure; web/src/features/dock/DockTabs.tsx:90-97 closeTab; web/src/features/terminal/useOpenTerminal.ts:27-33; web/src/features/prompts/PromptPieces.tsx:173-181 CopyButton
- **Evidence**: lib/notify.ts postFailure(title, reason, more) builds `{ ...more, ...reasonParts(reason), kind: "error", title }`. DockTabs.tsx:91-96 and useOpenTerminal.ts:28-33 spell out exactly that object by hand (`...reasonParts(messageOf(error)), area: "Actions", kind: "error", title`). PromptPieces.tsx:177 drifts: it puts `body: messageOf(error)` directly, skipping reasonParts, so a technical error text lands in the body instead of behind Details as postFailure's contract promises.
- **Verification**: DockTabs.tsx:90-97 and useOpenTerminal.ts:27-33 build `{...reasonParts(messageOf(error)), area, kind:'error', title}` by hand, which is exactly lib/notify.ts:59-65 postFailure. PromptPieces.tsx:173-181 puts `body: messageOf(error)` in directly, so raw error text shows in the body instead of behind Details. components/panel/actions.ts:23 is a legitimate exception, since it also feeds notifications.update. Small and contained, so low.
- **Impact**: Failure-notice shaping lives in 3 extra places; PromptPieces already shows raw technical text that every other failure hides behind Details.
- **Refactor direction**: Replace the three hand-built notices with `postFailure(title, messageOf(error), { area })`.
- **Severity & priority**: Low · priority 30 · confidence 0.82
- **Status**: partly fixed: PromptPieces declined (behaviour change)

### `r2-react-core-1` — RC-04 Effect with no dependency array resets state on every commit

- **Category**: react-core
- **Pattern**: RC-04 Effect with no dependency array resets state on every commit
- **Location**: web/src/features/chat/Composer.tsx:313-317 (Composer, the `disarm()` effect)
- **Evidence**: `useEffect(() => { if (armed !== null && (!busy || (armed === "button" && route !== "stop"))) { disarm(); } });` has no dependency array, so it runs after every commit of a ~600-line component that re-renders on each keystroke. It derives a reset of `armed` (from useArmedStop, line 151) from `busy` and `route`, which render already knows (`route = deliveryOf(chosen, busy)`, line 136).
- **Verification**: web/src/features/chat/Composer.tsx:312-316 is a `useEffect` with no dependency array. It calls `disarm()` when `armed` no longer fits `busy`/`route`, so it runs after every commit. `route` comes from `deliveryOf(chosen, busy)` at line 137 and is already known during render, which means the armed state shown could be derived there. Because it is a passive effect, the stale `armLine` (lines 317-322) can paint for one frame before the reset.
- **Impact**: Each time the condition holds, the component commits once with a stale armed state ('Press Esc again to stop the turn' line still shown) and then renders again. The effect also runs after every unrelated render, so the reset logic is hard to find and to reason about.
- **Refactor direction**: Derive the displayed armed state during render (`const shownArmed = armed !== null && busy && (armed !== "button" || route === "stop") ? armed : null`) and use it for `armLine` and the stop path, or disarm in the handlers that change `busy`/`route`. Then delete the effect.
- **Severity & priority**: Low · priority 30 · confidence 0.8
- **Status**: fixed (derived during render; the only visible difference is that a stale "Press … again" line no longer paints for one frame before clearing)

### `r2-state-orch-1` — Long-lived in-memory state never pruned for sessions that are gone

- **Category**: State management
- **Pattern**: Long-lived in-memory state never pruned for sessions that are gone
- **Location**: crates/overlord/src/swarm/hung.rs :: HungPass.episodes (l.500-512), hung_idle (l.335-434), hung_all (l.440-468)
- **Evidence**: HungEpisodes (HashMap keyed `<workspace>:<session>`, l.246) lives as long as overlordd inside HungPass. hung_idle removes an entry only on the `healthy` branch (l.395 `episodes.remove(&id)`), which is reached only for a session still listed with a pane running the agent in its own home; a session closed or retired, a pane without the agent, or a removed workspace all hit `continue` first (l.367-377), so their episode stays forever. hung_all then calls take_back_from for every told episode on every pass (l.454-466), including those of sessions that no longer exist, and session names are never reused (swarm/names.rs reserves every name), so the stale entries are never overwritten either. Compare swarm/reconcile.rs ReconcilePass, which prunes its in-memory `told` set each pass with `self.told.retain(|f| out.failed.contains(f))` (l.897).
- **Verification**: In hung.rs, an episode is removed only on the `healthy` branch (l.395-397). Sessions with no pane, or with a pane that fails the PROGRAM/own-home filter, hit `continue` first (l.367-377). Sessions that are no longer listed are never visited at all, so their episodes stay in the map for the daemon's life. hung_all (l.454-466) runs take_back_from for every told episode on every pass, dead sessions included. reconcile.rs:897 prunes its own set with `told.retain`. The only cost is unbounded memory growth and wasted DB calls; nothing fails.
- **Impact**: The map grows by one entry per session that ever hung and was then closed, and every pass runs a DB query for each of those dead sessions. The episode lifecycle cannot be understood from hung_idle alone: one reading suggests episodes end on recovery, but they can also outlive their session.
- **Refactor direction**: At the end of hung_all, retain only episodes whose `<key>:<name>` was in this pass's watched set (as ReconcilePass does with `told.retain`). Behaviour for live sessions does not change.
- **Severity & priority**: Low · priority 30 · confidence 0.75
- **Status**: declined: behaviour change

### `r2-state-web-1` — Singleton with mutable state (module-level app stores, test reset incomplete)

- **Category**: State management
- **Pattern**: Singleton with mutable state (module-level app stores, test reset incomplete)
- **Location**: web/src/lib/notify.ts:41 (notifications), web/src/features/chat/drafts.ts:5 (composerDrafts), web/src/features/chat/transcriptDepths.ts:5 (transcriptDepths), web/src/test/setup.ts:29-38
- **Evidence**: Three stateful stores are created once at module load and imported directly: `notifications` (28 modules import @/lib/notify or its re-export; 6 call notifications.* directly), `composerDrafts` (Composer, Footer, pwa, main), `transcriptDepths` (a `visit` Map plus sessionStorage, packages/core/src/chat/transcriptDepth.ts:26). test/setup.ts afterEach must reset the first two by hand (`notifications.clear()`, `composerDrafts.clearVisit()`, `localStorage.clear()`) but never resets `transcriptDepths` nor clears sessionStorage, where tabStore keeps depths and `overlord.reloaded-for`; pwa.test.ts:63 clears sessionStorage itself to compensate.
- **Verification**: web/src/test/setup.ts:28-42 resets only `notifications.clear()`, localStorage and `composerDrafts.clearVisit()`; it never resets `transcriptDepths` (a module-level `visit` Map, packages/core/src/chat/transcriptDepth.ts:26, created once at features/chat/transcriptDepths.ts:5) and never clears sessionStorage, which pwa.test.ts:63 clears itself to compensate. The isolation risk is real, but no failing test is shown and vitest isolates per file, so this is friction (low), not medium.
- **Impact**: State leaks between tests in one file for any store the setup list forgets; each new module-level store needs a matching manual reset in setup.ts that nothing enforces, so test isolation depends on remembering it.
- **Refactor direction**: Keep the core factories, but create the instances at the composition root (main.tsx) and provide them through one context/provider (or a single `appStores` object with a `resetForTest()`), so setup.ts rebuilds them per test instead of clearing each; at minimum add `window.sessionStorage.clear()` and a transcriptDepths reset to setup.ts afterEach.
- **Severity & priority**: Low · priority 30 · confidence 0.65
- **Status**: fixed

### `r2-clarity-web-3` — Inconsistent terminology (residual of round-1 clarity-web-1, partly fixed) and swapped local names

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology (residual of round-1 clarity-web-1, partly fixed) and swapped local names
- **Location**: web/src/features/sessions/TaskMenu.tsx:54-67 (subject prop, `title: task`, `ticket = word(vocab, "ticket")`); web/src/features/sessions/ (directory holding TicketsPage, TicketPanel, TicketHistory, TaskMenu); web/src/features/sessions/columns.tsx:79-556 (row.subject, 23 uses); web/src/features/sessions/TicketsPage.tsx:7,69 (useSessionsPage)
- **Evidence**: Round 1 renamed SessionsPage to TicketsPage but the Tasks page still lives in features/sessions/ and is fed by useSessionsPage, while TicketsPage.tsx's own doc says 'No row is a session'. The same TableTicket is `subject` (TaskMenu prop, PanelRow.subject), `ticket` (TicketPanel, ticketLink) and `task` (TaskMenu, route search param). Inside TaskMenu the names are crossed: `const { slug, session, title: task } = subject;` binds the ticket's TITLE string to `task`, while `const ticket = word(vocab, "ticket")` binds the user-facing NOUN to `ticket`; so `Steer ${session} (${task})` interpolates a title and `Delete ${ticket} ${slug}?` interpolates a noun.
- **Verification**: TaskMenu.tsx:63 binds the ticket's title to `task` (`title: task`), and :67 binds the vocab noun to `ticket` (`const ticket = word(vocab, "ticket")`). The same ticket arrives as the `subject` prop. TicketsPage.tsx:7,69 still uses useSessionsPage, under features/sessions/, while its own doc at :37 says no row is a session. The local renames are safe. Moving the directory is wider churn but still only renames.
- **Impact**: Within one 250-line component `task` and `ticket` are neither the entity nor each other, inverting their meaning elsewhere in the slice; a reader editing a message string must trace each binding. Searching for the Tasks page finds it under 'sessions'.
- **Refactor direction**: In TaskMenu rename the prop `subject`->`ticket`, `task`->`title`, and the vocab word `ticket`->`ticketWord` (as `nobody`/`main` already are words). Move features/sessions/{TicketsPage,TicketPanel,TicketHistory,TicketLinks,TaskMenu,columns}.tsx to features/tickets/ (keeping vocab's internal `ticket` term id, per packages/core/src/vocab.ts). LSP renames/rename_file only.
- **Severity & priority**: Low · priority 28 · confidence 0.75
- **Status**: partly fixed: directory move not done (wide churn)

### `r2-design-orch-5` — Duplicated logic (DRY): per-module poison-tolerant db lock copy left after round 1 (design-orch-6 partly fixed)

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): per-module poison-tolerant db lock copy left after round 1 (design-orch-6 partly fixed)
- **Location**: crates/overlord/src/swarm/start.rs lock (L28-30)
- **Evidence**: crates/overlord/src/locks.rs:6 now provides `pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T>`, yet swarm/start.rs:28 still defines its own `fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> { db.lock().unwrap_or_else(PoisonError::into_inner) }` and uses it 5 times (L181, L227, L265, L270, L275). Same copies remain in held files merge/attach.rs:31, cli/merge.rs:54, cli/upgrade.rs:87, rpc/hosting.rs:166, rpc/supervisor/mod.rs:392.
- **Verification**: swarm/start.rs:28-30 redefines `lock` with the same body as the generic locks.rs:6 `lock<T>`, and start.rs uses its copy 5 times (L181, L227, L265, L270, L275). swarm/start.rs is not held, so the copy can be replaced directly by `use crate::locks::lock`.
- **Impact**: The poisoned-mutex policy still has a copy in a free file of this slice; it is the kind of copy a later policy change misses.
- **Refactor direction**: Delete swarm/start.rs's lock and import crate::locks::lock; do the same in the held files when their tickets land.
- **Severity & priority**: Low · priority 28 · confidence 0.95
- **Status**: fixed

### `r2-arch-web-3` — Barrel named after a component that no longer exists; table module has two kinds of entry point

- **Category**: Architecture coherence
- **Pattern**: Barrel named after a component that no longer exists; table module has two kinds of entry point
- **Location**: web/src/features/table/DataTable.tsx:1-3
- **Evidence**: DataTable.tsx is now 3 lines of re-exports (COMPACT_ICON from ./compact, type AttentionTone from ./rows, useDataTable from ./useDataTable) and defines no DataTable component. The page features import table pieces through it (inbox/InboxPage.tsx:20, roles/RolesPage.tsx:9, processes, schedules, sessions/TicketsPage.tsx:15) and also directly through internal files (TableEmpty.tsx, Pager.tsx, panelParts.tsx, features.ts, route.ts, panelRoute.ts): 7 distinct table files are imported from outside the module.
- **Verification**: features/table/DataTable.tsx holds 3 lines of re-exports and no DataTable component. Pages import through it (InboxPage:20, RolesPage:9, ProcessesPage:18, SchedulesPage:8, TicketsPage:15) and also reach Pager, panelParts, TableEmpty, features, route and panelRoute directly, so the barrel encapsulates nothing.
- **Impact**: A reader looking for the DataTable component finds a barrel. The module's public surface is unclear: some exports go through the barrel and others reach internals, so the barrel does not encapsulate anything.
- **Refactor direction**: Either import useDataTable, AttentionTone and COMPACT_ICON from their own files and delete DataTable.tsx, or make one explicitly named public entry (e.g. features/table/index.ts) that re-exports every symbol the pages use (useDataTable, TableEmpty, Pager, panelParts, Col/oneOf, route helpers) and have the pages import only that.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r2-clarity-web-2` — Misleading name: a 'task link' that opens the session chat

- **Category**: Code clarity
- **Pattern**: Misleading name: a 'task link' that opens the session chat
- **Location**: web/src/features/inbox/InboxPage.tsx:149-155 (taskLinkOf), :165, :257; web/src/features/inbox/columns.tsx:106-114, 241-245 (taskLink param); web/src/features/inbox/TodoPanel.tsx:53-62, 133 (taskLink prop)
- **Evidence**: taskLinkOf(s: TableTicket) returns `sessionLink(s.session, project)` and null when the ticket has no session: it is a link to the carrying session's chat, as columns.tsx:106 itself says ('a link to its session's chat, `taskLink`'). On the Tasks page the parallel name means something else: TicketsPage.tsx:80 `ticketLink(slug)` opens the ticket's own panel via hrefOfTicket. The parameter is also the single letter `s`, which in this slice usually stands for a session.
- **Verification**: InboxPage.tsx:149-155 taskLinkOf(s) returns sessionLink(s.session, project), or null when no session holds the ticket. So it links to the session's chat, as columns.tsx:106 says itself. Elsewhere ticketLink opens the ticket panel (TicketsPage.tsx:80, core panel/context), so the name points at the wrong destination. It is only a naming issue.
- **Impact**: A reader (or agent searching for 'taskLink') expects the task's panel, as on the Tasks page, and has to read the body to learn it opens a session chat and disappears when no session holds the task; the two features use near-identical names for different destinations.
- **Refactor direction**: Rename taskLinkOf/taskLink to sessionChatLinkOf/sessionChatLink (or carrierChatLink) in InboxPage, columns.tsx and TodoPanel, and the parameter `s` to `ticket`. Pure renames via LSP.
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: fixed

### `r2-complex-daemon-6` — Repeated guard clauses in a long function

- **Category**: Appropriate complexity
- **Pattern**: Repeated guard clauses in a long function
- **Location**: crates/overlord/src/watcher/run.rs:80-179 tick
- **Evidence**: 100 lines, 20 branches. Three consecutive early exits (`!enabled`, `!ticket.is_open()`, `ticket.session` None) each repeat `store::pause(&db,key,slug)?; return Ok(())`; the `Turns::None`/`Turns::Unchanged` arms repeat the same `run.skip(&db, ReadTo{..})` construction; followed by infer, fact merge, stage clamp and record_success in the same body.
- **Verification**: watcher/run.rs:96-110 repeats `store::pause(&db, key, slug)?; return Ok(())` for three consecutive guards. The `Turns::None` and `Turns::Unchanged` arms (116-133) build the same `run.skip(&db, ReadTo{..})` and differ only in how they wrap the cursor. This is minor duplication and the low rating is correct.
- **Impact**: The decision 'should this watcher keep ticking' is spread inline with the model inference pipeline.
- **Refactor direction**: Extract `fn runnable(db,key,slug) -> Result<Option<(Row,Ticket,&str)>>` that pauses once, and fold the two skip arms into one match arm producing the cursor.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: fixed

### `r2-complex-web-9` — Long function with interleaved gesture, fullscreen and zoom logic

- **Category**: Appropriate complexity
- **Pattern**: Long function with interleaved gesture, fullscreen and zoom logic
- **Location**: web/src/components/ImageViewer.tsx: Viewer (lines 170-396)
- **Evidence**: ~227 lines, est. CC 33. Four refs plus two more (tap, swipe), 2 state, 3 effects and gesture handlers (`doubled`, tap/swipe tracking) in the same function as the JSX. One effect (fullscreen follow) contains a redundant compound `document.fullscreenElement !== el && document.fullscreenElement === null`.
- **Verification**: Viewer starts at ImageViewer.tsx:170 and the file ends at line 396. The condition at line 215, `document.fullscreenElement !== el && document.fullscreenElement === null`, is redundant: `el` is non-null at that point (line 202 returns early otherwise), so `=== null` already implies `!== el`. Simplifying it changes no behaviour.
- **Impact**: The gesture and fullscreen rules are not testable without mounting the viewer. The redundant condition shows the logic is hard to read.
- **Refactor direction**: Extract `useFullscreenSync(popup, expanded, setExpanded)` and `useViewerGestures(zoom, expanded, …)`; simplify the condition to `document.fullscreenElement === null`.
- **Severity & priority**: Low · priority 25 · confidence 0.8
- **Status**: fixed

### `r2-dead-daemon-10` — Unreferenced export (test-only builder)

- **Category**: Dead code
- **Pattern**: Unreferenced export (test-only builder)
- **Location**: crates/overlord/src/lavish/runtime.rs Lavish::at_version (l.344) and the version override it sets (l.266)
- **Evidence**: rg -w at_version crates: definition, a doc mention in lavish/tools.rs:40, and src/tests/lavish_runtime.rs:101 only. No production code (daemon, cli, examples) calls it; tools.rs:40 cites a `just lavish-upgrade-check` recipe, which cannot call a Rust method.
- **Verification**: `Lavish::at_version` (lavish/runtime.rs:344) has only one caller, src/tests/lavish_runtime.rs:101. Its doc (runtime.rs:341-342) and lavish/tools.rs:40 claim `just lavish-upgrade-check` uses it. The justfile recipe at lines 168-179 only installs the version and runs `lavish-lint`, so no Rust code calls it, and the docs are stale. The `version` field (runtime.rs:266-267) can only be set through this builder.
- **Impact**: A pub override path that production never takes, with a doc implying an upgrade-check caller.
- **Refactor direction**: Gate at_version and its field behind #[cfg(test)] or remove them, and fix the doc in lavish/tools.rs:40.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r2-dead-orch-3` — A leftover rename alias that is now removable

- **Category**: Dead code
- **Pattern**: A leftover rename alias that is now removable
- **Location**: crates/overlord/src/swarm/worktree.rs l.341-343 (`ticket_worktree as subject_worktree`)
- **Evidence**: `pub use self::{ticket_branch as subject_branch, ticket_worktree as subject_worktree};` is documented as 'The old names, kept for importers another ticket is editing (`cli/merge.rs`, `swarm/dispatch.rs`, `swarm/pr_facts.rs`)'. swarm/dispatch.rs is no longer in the held-files list, and it is the only user of subject_worktree (dispatch.rs:26 import, :320 call). These aliases were introduced by round 1's subject-to-ticket rename.
- **Verification**: worktree.rs:343 re-exports `ticket_worktree as subject_worktree`. Its only user is swarm/dispatch.rs:26 (import) and :320 (call), and dispatch.rs is neither in held-files.tsv nor matched by an off-limits pattern. The same line also holds subject_branch, which pr_facts.rs (held) still uses, so only that one name can be dropped from it.
- **Impact**: One function has two names. A reader looking for the worktree creator by either name finds a re-export instead of the definition.
- **Refactor direction**: Point swarm/dispatch.rs at `ticket_worktree` and drop `ticket_worktree as subject_worktree` from the re-export.
- **Severity & priority**: Low · priority 25 · confidence 0.9
- **Status**: fixed

### `r2-dead-web-2` — Unused runtime dependency

- **Category**: Dead code
- **Pattern**: Unused runtime dependency
- **Location**: web/package.json: dependencies["@shadcn/react"] (line 42)
- **Evidence**: rg -n '@shadcn/react' over the whole repository (excluding node_modules and bun.lock) matches only web/package.json:42; no file under web/, packages/, plugin-sdk/ or extension/ imports it. It has been unreferenced since the initial snapshot (git log -S finds only caf56bd63).
- **Verification**: Outside node_modules and bun.lock, the only match for `@shadcn/react` in the repo is web/package.json:42. Nothing imports it. web/package.json and web/bun.lock are not in held-files.tsv.
- **Impact**: An unused package is installed, locked (web/bun.lock:18,501), audited and upgraded for nothing, and suggests to a reader that shadcn's runtime package backs the UI when the vendored components/ui files use @base-ui/react.
- **Refactor direction**: Remove @shadcn/react from web/package.json dependencies and regenerate the lockfile.
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r2-dead-web-4` — Unreferenced exports reintroduced by the round-1 table split (round-1 dead-web-4 marked fixed)

- **Category**: Dead code
- **Pattern**: Unreferenced exports reintroduced by the round-1 table split (round-1 dead-web-4 marked fixed)
- **Location**: web/src/features/table/rows.tsx: FlashTone (109), foldLabelOf (20), onControl (29); web/src/features/table/toolbarMenus.tsx: FilterMenuItems (50); web/src/features/table/Toolbar.tsx: ToolbarCount (82), ToolbarSearch (91), ToolbarTools (109)
- **Evidence**: rg -w over web/src, packages, plugin-sdk and extension finds each name only inside its defining file (e.g. foldLabelOf used at rows.tsx:282,285; onControl at rows.tsx:211; FilterMenuItems at toolbarMenus.tsx:135,281; FlashTone at rows.tsx:111,135). Round 1 reported FlashTone (then in DataTable.tsx) as an unneeded export and marked it fixed; the split into rows.tsx kept `export`. None is imported by a test or story.
- **Verification**: Searched web/src, packages, plugin-sdk and extension: FlashTone, foldLabelOf and onControl appear only in rows.tsx (lines 109/135, 20/282, 29/211); FilterMenuItems only in toolbarMenus.tsx (50/135/281); ToolbarCount, ToolbarSearch and ToolbarTools only in Toolbar.tsx (82-122, 194-281). The web tsconfig has no isolatedDeclarations, so dropping `export` is safe even where the types appear in exported props.
- **Impact**: The table module's surface looks wider than it is: a reader of rows.tsx / toolbarMenus.tsx cannot tell which helpers other files depend on.
- **Refactor direction**: Drop the `export` keyword on these module-local helpers and types (keep exports for types that appear in another module's signature).
- **Severity & priority**: Low · priority 25 · confidence 0.85
- **Status**: fixed

### `r2-react-core-2` — RC-04 Effect resets state from a prop change (round-1 react-core-3 remainder)

- **Category**: react-core
- **Pattern**: RC-04 Effect resets state from a prop change (round-1 react-core-3 remainder)
- **Location**: web/src/features/chat/Composer.tsx:274-278 (Composer, `setChosen(null)` on `busy`)
- **Evidence**: `useEffect(() => { if (!busy) { setChosen(null); } }, [busy]);`. Round 1 marked react-core-3 'partly fixed': useHighlight, useObjectUrl and useWidth now keep the value with its input, but this Composer site is unchanged. `deliveryOf(chosen, busy)` (packages/core/src/chat/delivery.ts:49) already returns null when not busy, so the effect only clears state after a commit.
- **Verification**: Composer.tsx:274-278 resets `chosen` in an effect keyed on `busy`. `deliveryOf` (packages/core/src/chat/delivery.ts:49-51) already returns null when not busy, so the effect only clears a stale value one commit late. That costs an extra render and repeats the reset-in-effect pattern that round 1 removed elsewhere. To keep behaviour, `chosen` must still be gone when the next turn starts, so the fix has to clear it on the busy→idle transition: either reset during render when `busy` changes, or store the value with its turn.
- **Impact**: One extra commit each time a turn ends. Composer still uses the reset-in-Effect pattern that round 1 removed from the three hooks.
- **Refactor direction**: Keep `chosen` with the turn it was made in (store `{ chosen, busySince }`, or reset during render with a `prevBusy` state comparison), or clear it in `deliverTo` (line 302), which already calls `setChosen(null)` after a send. Then delete the effect.
- **Severity & priority**: Low · priority 25 · confidence 0.75
- **Status**: fixed

### `r2-design-orch-7` — Duplicated logic (DRY): three copies of the active-member query scaffolding

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): three copies of the active-member query scaffolding
- **Location**: crates/overlord/src/merge/train.rs members_of (L150-160), members_of_train (L162-172), active_members (L174-184)
- **Evidence**: Each function repeats `db.conn().prepare(&format!("SELECT {MEMBER_COLUMNS} FROM {MEMBER_FROM} WHERE m.workspace=?1 AND ... AND m.ended_ts IS NULL ORDER BY ..."))?; stmt.query_map(params, member_of)?.collect::<rusqlite::Result<Vec<_>>>()?` and differ only in one WHERE term and the ORDER BY. The 'active = ended_ts IS NULL' rule is spelled in all three.
- **Verification**: train.rs:151-184 has three functions (members_of, members_of_train, active_members) that each repeat the prepare/format of MEMBER_COLUMNS/MEMBER_FROM, the `m.ended_ts IS NULL` predicate and the query_map/collect. They differ only by one WHERE term and the ORDER BY. train.rs is free.
- **Impact**: A change to what an active member is (e.g. a new ended state) must be made in three SQL strings.
- **Refactor direction**: Add one private `active_members_where(db, filter_sql, params, order)` helper that owns the `ended_ts IS NULL` predicate and the collect, and make the three public functions one-liners over it.
- **Severity & priority**: Low · priority 24 · confidence 0.85
- **Status**: fixed

### `r2-arch-daemon-4` — Circular dependency processes<->footprint, with the processes loop composing footprint from the daemon runtime

- **Category**: Architecture coherence
- **Pattern**: Circular dependency processes<->footprint, with the processes loop composing footprint from the daemon runtime
- **Location**: crates/overlord/src/processes/loop_.rs:18-21,52-62 (ProcessLoop::overlordd); crates/overlord/src/footprint/ranked_for.rs:14-15; crates/overlord/src/footprint/scan.rs:17; crates/overlord/src/footprint/store.rs:9
- **Evidence**: footprint imports processes::load::{Load, Ranked} and processes::pass::RankRequest (3 files). processes/loop_.rs imports footprint::ranked_for::{DoorOptions, FootprintDoor, git_root_of} and footprint::runner::Runner and builds the door itself from crate::daemon::compose::Runtime. That gives processes->footprint (2 refs) and footprint->processes (6 refs), and the processes loop also depends on the composition root.
- **Verification**: The cycle is real: processes/loop_.rs:19-21 imports daemon::compose::Runtime and footprint::{ranked_for,runner}, while footprint/ranked_for.rs:14-15, scan.rs:17 and store.rs:9 import processes::load/pass. That is 4 production references, not 6; the others are test modules. ProcessLoop::new already takes a trait object, so only the convenience constructor overlordd() couples the two. Its sole caller is daemon/compose.rs:370, which is not held, so the door can be built in compose.rs instead.
- **Impact**: Neither subsystem can be changed or tested in isolation. Changing the ranked-load types ripples both ways, and wiring that belongs to the composition root lives inside the processes subsystem.
- **Refactor direction**: Move the shared Load/Ranked/RankRequest value types into a small neutral module (e.g. processes::load stays, footprint depends on it only) and build FootprintDoor in daemon/compose.rs, passing it into ProcessLoop as a trait object, so processes no longer imports footprint or daemon::compose.
- **Severity & priority**: Low · priority 22 · confidence 0.7
- **Status**: fixed

### `r2-clarity-orch-5` — Cryptic / overloaded single-letter names left by the round-1 rename

- **Category**: Code clarity
- **Pattern**: Cryptic / overloaded single-letter names left by the round-1 rename
- **Location**: crates/overlord/src/merge/slots/plan.rs:142-158 (queue_order(slot, b)); swarm/waiting_on.rs:513,539,582,608,695 (m: &Slot)
- **Evidence**: queue_order compares `slot` against `b` — a half-renamed a/b pair, so the comparator reads `slot.size.rank().cmp(&b.size.rank())`. In swarm/waiting_on.rs five functions name a `&Slot` parameter `m`, while in merge/train.rs `m` is consistently a `&Member` (end_member, carried_merged, active_members loops) — and waiting_on.rs:554 passes `m.slot_no` into train lookups where `m` reads as a member.
- **Verification**: merge/slots/plan.rs:142 declares `queue_order(slot: &Slot, b: &Slot)`, a half-renamed comparator pair. swarm/waiting_on.rs names `m: &Slot` at lines 513, 539, 582, 608, 645 and 695, and passes m.slot_no into train lookups at 554/557, while `m` means a Member in merge/train.rs. These are local renames confined to two files that are not held.
- **Impact**: The asymmetric comparator pair and the m=slot vs m=member clash slow reading of the plan ordering and the train-wait logic.
- **Refactor direction**: Rename queue_order's params to `left`/`right` (or `a`/`b` both); rename waiting_on.rs's `m: &Slot` to `slot`.
- **Severity & priority**: Low · priority 22 · confidence 0.85
- **Status**: fixed (swarm/waiting_on.rs part only; plan.rs is another package's)

### `r2-clarity-rustlib-4` — Cryptic names: a one-letter `c` context next to `ctx` in the same function, both mutated

- **Category**: Code clarity
- **Pattern**: Cryptic names: a one-letter `c` context next to `ctx` in the same function, both mutated
- **Location**: crates/overlord-core/src/guard/rules/git.rs:361-420 git_handed (`let mut c = Ctx { cwd, ..ctx.clone() }` at 392), 456 subcommand(…, c: &Ctx), 490 secret_scan(kind, c: &Ctx)
- **Evidence**: git_handed holds two contexts: `ctx` (the shell's) and `c` (git's own, after `-C`), and writes both (`ctx.remotes_written = true; c.remotes_written = true;` at 398-399), then passes `c` to `deeper`, `shell_alias_child`, `split_words` and `(c.run_text)`. Every other rule module names the parameter `ctx`; `subcommand` and `secret_scan` take `c: &Ctx` instead.
- **Verification**: git.rs:392 does `let mut c = Ctx { cwd, ..ctx.clone() }` next to `ctx`, and :398-399 writes both (`ctx.remotes_written = true; c.remotes_written = true;`). `c` then flows to deeper, run_text, split_words and subcommand (git.rs:456), which with secret_scan (:490) take the parameter as `c: &Ctx` where sibling rules use `ctx`. This is a naming issue, so low. Renaming it git_ctx is safe.
- **Impact**: Which of the two contexts a line reads or writes (shell cwd vs git's -C cwd) is the crux of the push/branch checks, and a one-letter name hides it; mixing `ctx`/`c` across sibling functions breaks the one-name-per-concept convention.
- **Refactor direction**: Rename `c` to `git_ctx` (or `in_repo`) in git_handed, subcommand and secret_scan; keep `ctx` for the shell's context.
- **Severity & priority**: Low · priority 22 · confidence 0.8
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-clarity-web-8` — Inconsistent terminology: profile vs role for one concept

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: profile vs role for one concept
- **Location**: web/src/features/prompts/RoleFinalPrompt.tsx:24,34-41,76-99 (prop `profile: Profile`, text "the {profile} role"); web/src/features/prompts/SessionPromptTab.tsx:98,125 (`const role = promptRoleOf(status.data.profile)` then `<RoleFinalPrompt profile={role}>`); web/src/features/settings/roles/RolesPane.tsx:324 (`profile={role.role}`); web/src/features/chat/StateChip.tsx:49-60 and SessionChat.tsx:67,179,187 (`profile` = the role title string)
- **Evidence**: The same concept is `role` in 728 non-test mentions and `profile` in the API type (Profile) and in props. A call site reads `profile={role}` and `profile={role.role}`, so the value is named role on the left and profile on the right; StateChip.profile is a display title string, RoleFinalPrompt.profile is the Profile id. The component is called RoleFinalPrompt yet its docs say "a session of role `profile`".
- **Verification**: I checked each call site the finding cites. RolesPane.tsx:324 passes `profile={role.role}` and SessionPromptTab.tsx:98,125 passes `profile={role}`, so the value is called `role` where it is computed and `profile` where it is passed in. RoleFinalPrompt.tsx:24,38 types the prop `profile: Profile`, an id, while StateChip.tsx:59-60 uses a prop of the same name, `profile: string | null`, for a display title (SessionChat.tsx:179 passes `profileName`). This is only a naming inconsistency, so it rates low.
- **Impact**: A reader cannot tell whether `profile` is an id, a title or a role, and searching for one word misses the other; the same prop name carries an id in one component and a display string in another.
- **Refactor direction**: Rename the component props to `role` (id) and `roleTitle` (display string); keep the generated Profile type name and map at the boundary. LSP renames, behaviour unchanged.
- **Severity & priority**: Low · priority 22 · confidence 0.8
- **Status**: fixed

### `r2-complex-orch-11` — Long function; repeated record construction

- **Category**: Appropriate complexity
- **Pattern**: Long function; repeated record construction
- **Location**: crates/overlord/src/swarm/restore.rs:210-310 (fn seed)
- **Evidence**: ~109 logic lines, nesting 3-4 (for > let-else > match), six `SeedEntry { kind: Some(..), name: Some(..), ..default }` literals across two loops that differ only in kind/why; two almost identical loops (sessions, main).
- **Verification**: In swarm/restore.rs:210-320, `seed` builds six `SeedEntry` literals (at 218, 237, 247, 265, 290 and 304) across two loops of the same shape, varying only kind/name/why/session. It also re-prepares the `SELECT workspace` statement on every loop iteration (243-246). This is one-shot import code, so the impact is low.
- **Impact**: Medium duplication in a one-shot import; harder to see which refusal reasons exist.
- **Refactor direction**: Helpers `ignored(kind,name,why)`/`imported(kind,ws,name,session)` and one `seed_group` per loop returning (imported, ignored).
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: fixed

### `r2-complex-rustlib-8` — High-CC hand-written option parser with a long else-if chain

- **Category**: Appropriate complexity
- **Pattern**: High-CC hand-written option parser with a long else-if chain
- **Location**: crates/overlord-core/src/guard/rules/git.rs: fn parse_push_args (l.838-905)
- **Evidence**: ~72 lines, ~29 decision points in one `while` with a 14-way `else if` chain, with `i` mutated at four different points (`i += 1` inside branches, `i = repo_option.end`, final `i += 1`). Seven mutable locals accumulate the result.
- **Verification**: I checked crates/overlord-core/src/guard/rules/git.rs:838-905. parse_push_args is one `while` loop with 14 `else if` branches, many with `||` alternatives. Eight mutable locals (seven flags plus the PushTags struct) collect the result. The cursor `i` moves in four places (l.854, 866, 870, 880) plus the `+= 1` at the end of each pass. It works, but each branch has to know how many words it consumes. That is a comprehension cost, not a runtime risk.
- **Impact**: The cursor arithmetic is error-prone: each branch decides how many words it consumes and the tail adds one more. A new flag needs a decision on `i`.
- **Refactor direction**: Replace the chain with a `match` on the flag classified into an enum (All, Tags, FollowTags(bool), Recurse(Option), Dry, Delete, Force, Repo, SkipNext, Cluster) that returns words consumed, so the loop owns the cursor in one place.
- **Severity & priority**: Low · priority 22 · confidence 0.75
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-complex-web-5` — Long component: 236 lines, est. CC 43, mixes derived-state computation with rendering and four dialogs

- **Category**: Appropriate complexity
- **Pattern**: Long component: 236 lines, est. CC 43, mixes derived-state computation with rendering and four dialogs
- **Location**: web/src/features/settings/Row.tsx: Row (lines 127-362) with useFocusKeptRow (lines ~60-120)
- **Evidence**: Row computes ~20 locals (id, phone, text, head/rest, warning, ids{desc,error,warn}, props, inline, trouble, detail, asks, restarts, …) before the JSX, with nested ternaries such as `text === "" ? "" : rest === "" ? ... : ...`, then renders the row, an alert dialog and conditional notes in one tree. Also `Control` (line 401, 28 lines, CC 13) is a switch over control kinds.
- **Verification**: Row (web/src/features/settings/Row.tsx:128-362) is mostly flat presentational JSX. Focus handling is already extracted into useFocusKeptRow (~79-120). It holds about 12 locals and one nested ternary for ids.desc (146). It has one inline confirm AlertDialog (320-359) beside RemoveDialog (365), so two dialogs, not the four the title claims. Extracting the confirm dialog and the describedBy ids is minor comprehension friction, so low.
- **Impact**: The aria-describedby id logic, phone folding and confirmation flow cannot be changed independently. The nested ternaries are error-prone.
- **Refactor direction**: Extract `rowDescribedBy(row, state, id)` as a pure function returning the ids object, move the confirm dialog into its own component beside RemoveDialog, and replace the nested ternary with an array filter/join.
- **Severity & priority**: Low · priority 22 · confidence 0.55
- **Status**: fixed

### `r2-dead-daemon-8` — Unreferenced export (test-only wrapper)

- **Category**: Dead code
- **Pattern**: Unreferenced export (test-only wrapper)
- **Location**: crates/overlord/src/pins.rs end_due (l.1501-1509)
- **Evidence**: rg -w end_due crates (non-comment): definition and src/tests/pins.rs:10,494 only; pins_pass.rs mentions it only in a doc comment. Production ends pins through end_due_with / the to-do variant.
- **Verification**: `pins::end_due` (pins.rs:1501-1509) is not gated and only calls `end_due_with(..., &TodoReads::new())`. Its only call sites are in src/tests/pins.rs:10,494. The boot loop calls `end_due_with` directly (pins_pass.rs:15,104), yet pins.rs:8 and pins_pass.rs:1 name `end_due` as the production entry point. It is one unused item.
- **Impact**: The module doc (l.8) and pins_pass.rs:1 point readers at end_due as the production entry point, but the boot loop does not call it.
- **Refactor direction**: Delete end_due and point the tests and doc links at end_due_with, or move it into src/tests/pins.rs as a helper.
- **Severity & priority**: Low · priority 22 · confidence 0.85
- **Status**: deferred: github-app-overlordd (swarm/pins_pass.rs)

### `r2-dead-orch-5` — An unreferenced export

- **Category**: Dead code
- **Pattern**: An unreferenced export
- **Location**: crates/overlord/src/swarm/parts.rs BY_MIGRATION (l.478-479)
- **Evidence**: `pub const BY_MIGRATION: &str = "migration";` ('Who saved a layer, as its revision records it.') has zero references anywhere in crates/, tests included (`rg -w BY_MIGRATION crates/` returns only the definition). This is round 1 finding dead-orch-5 (deferred: sec-api-trust). swarm/parts.rs is now free and the constant is still there. The value is written as SQL literals in overlord-db migrations.rs:4271/4612/4903, which cannot depend on overlord.
- **Verification**: grep across crates/ finds BY_MIGRATION only at its definition, swarm/parts.rs:479. parts.rs is lifted, so the constant can be deleted with no other change. The migrations cannot reference it because of the crate direction.
- **Impact**: It looks like a recognised revision author value that some code writes or matches on, but nothing does.
- **Refactor direction**: Delete the constant. If migrations do write 'migration' as a layer's author, have them reference the constant instead.
- **Severity & priority**: Low · priority 22 · confidence 0.9
- **Status**: fixed

### `r2-dead-orch-6` — A trait parameter that no implementation reads

- **Category**: Dead code
- **Pattern**: A trait parameter that no implementation reads
- **Location**: crates/overlord/src/swarm/fallback.rs FallbackOps::recorded (l.306, impl l.765); callers l.579, l.666
- **Evidence**: `fn recorded(&self, db: &Db, key: &str, profile: Profile, name: &str) -> Option<String>;` has two implementations: SwarmFallback (fallback.rs:765, `_profile: Profile`) and the test fake (tests/pools.rs:1284-1289, `_profile`). Neither reads `profile`, and both callers pass `a.profile`. The equivalent trait in hung.rs:252 (`fn recorded(&self, db, key, name)`) has no profile parameter.
- **Verification**: FallbackOps::recorded (fallback.rs:306) takes `profile`, but neither implementation reads it: SwarmFallback at l.765 and the test fake at tests/pools.rs:1284-1292 both name it `_profile`. Both callers (l.579, l.666) pass a.profile. The equivalent trait in hung.rs:252 has no profile parameter.
- **Impact**: The signature suggests the recorded session file depends on the role, which it does not, and it differs from the hung.rs twin for no reason.
- **Refactor direction**: Drop `profile` from FallbackOps::recorded, its two implementations and its two callers, which matches hung.rs's signature.
- **Severity & priority**: Low · priority 22 · confidence 0.88
- **Status**: fixed

### `r2-design-orch-3` — SRP violation: generic process-stop primitives housed in the model-switching module

- **Category**: Design principle adherence
- **Pattern**: SRP violation: generic process-stop primitives housed in the model-switching module
- **Location**: crates/overlord/src/swarm/set_model.rs StopFn (L39), sigterm (L42-48), stop_timeout (L51-53), stop_and_wait (L57-79)
- **Evidence**: set_model.rs's module doc covers switching a session's model and `session restart`, yet it also defines the crate's SIGTERM seam and the 'stop then wait for the pane to empty' loop. Those are imported by unrelated callers: swarm/reassign.rs:14 (`StopFn, stop_and_wait`) and cli/subject.rs:29 (`sigterm`). The same file also hosts the CatalogSource/LiveCatalog/FixedCatalog seam (L92-121) used by watch429/pass.rs:38. stop_timeout is a one-line wrapper over rpc::supervisor::STOP_TIMEOUT.as_secs_f64().
- **Verification**: set_model.rs:39-79 defines StopFn, sigterm and stop_and_wait, and reassign.rs:14 and cli/subject.rs:29 import them. CatalogSource/LiveCatalog/FixedCatalog (L92-121) are used by watch429/pass.rs:38 and fallback.rs:34. stop_timeout (L51) is called only from a test (tests/lifecycle_cli/set_model_edges.rs:12). This is the module mixing concerns the finding describes, but it causes no runtime risk.
- **Impact**: Ticket reassignment and the subject CLI depend on the model-switching module for process control; a change to set_model's dependencies or a split of it ripples into reassign and cli/subject, and readers looking for how a session is stopped do not find it under its name.
- **Refactor direction**: Move StopFn, sigterm and stop_and_wait to a small swarm/stop-agent module (or next to swarm/stop.rs), and CatalogSource with its two impls next to swarm/models.rs; re-point the imports in reassign.rs, cli/subject.rs (when free), fallback.rs, hung.rs and watch429/pass.rs. No behaviour change.
- **Severity & priority**: Low · priority 22 · confidence 0.8
- **Status**: fixed

### `r2-react-arch-3` — Rule 24: hand-written React.memo blanket while React Compiler is enabled

- **Category**: react-architecture
- **Pattern**: Rule 24: hand-written React.memo blanket while React Compiler is enabled
- **Location**: web/src/features/chat/{Message.tsx:162,Group.tsx:45,Thinking.tsx:6,ToolCall.tsx:38,AskCard.tsx:227,Composer.tsx:114,TicketCard.tsx:222,UserApprovalCard.tsx:23,NodeApprovalCard.tsx:55}, web/src/components/Markdown.tsx:411, web/src/features/settings/{Row.tsx:127,ScheduleRow.tsx:141}, web/src/features/files/FileBody.tsx:62, web/src/features/usage/ForecastPlot.tsx:252
- **Evidence**: web/vite.config.ts:59 runs `babel({ presets: [reactCompilerPreset()] })`, and package.json:83 pins babel-plugin-react-compiler 1.0.0. Fourteen components outside components/ui are still wrapped in `memo(function …)`. The ForecastPlot comment ('Memoised so a pointer sweeping the chart draws only the cursor') states the equality goal that the compiler already gives a compiled parent. Outside components/ui there are also 18 useMemo and 34 useCallback calls; useDataTable/rows/header and four other table files opt out with "use no memo", so manual memo is only load-bearing where a parent opts out.
- **Verification**: vite.config.ts:59 enables reactCompilerPreset (package.json:83 pins compiler 1.0.0). The fourteen `memo(function …)` wrappers listed exist at the cited lines (e.g. Message.tsx:162, Markdown.tsx:411, ForecastPlot.tsx:252), and seven table files opt out with "use no memo". This is two memoisation mechanisms with unclear load-bearing status; removing the wrappers needs per-parent profiling, but it changes render counts, not output.
- **Impact**: There are two memoisation mechanisms to keep in sync. Readers cannot tell which wrappers are load-bearing, for example below a "use no memo" table parent, and which are redundant. Each wrapper also adds a prop-equality contract that new props can silently break.
- **Refactor direction**: Remove `memo` (and useCallback/useMemo that exist only for referential equality) from components whose parents are compiled. Keep it, with a one-line why, only where the parent opts out ("use no memo" table files) or where a profile shows a gain. Do this one feature at a time and check with the React DevTools Profiler.
- **Severity & priority**: Low · priority 22 · confidence 0.65
- **Status**: partly fixed: removed the 2 provably redundant wrappers; the other 7 in my files stay

### `r2-react-core-3` — RC-04/RC-07 parent state seeded from a mount-only Effect with exhaustive-deps suppressed

- **Category**: react-core
- **Pattern**: RC-04/RC-07 parent state seeded from a mount-only Effect with exhaustive-deps suppressed
- **Location**: web/src/features/chat/Composer.tsx:247-256
- **Evidence**: `// biome-ignore lint/correctness/useExhaustiveDependencies: once, on mount` above `useEffect(() => { if (kept !== null && kept.cited.length > 0) { setCited((now) => [...kept.cited, ...]) } }, []);`. This is round 1's `state-web-6`, deferred then because features/chat was held; features/chat is now lifted (offlimits.md) and the code is unchanged.
- **Verification**: Composer.tsx:248-257 is a mount-only effect, with a biome-ignore suppressing exhaustive-deps, that writes the parent's `cited` state (`setCited`, the prop at line 87, owned by useSessionChat at SessionChat.tsx:74) from `kept`, the draft read at line 141. The parent's first commit therefore lacks the draft excerpts. features/chat is lifted from the off-limits list, but the fix moves seeding into useSessionChat (packages/core) and must keep the merge of any `now` citations, so it is a cross-module change rather than a one-line edit.
- **Impact**: The first commit shows the parent's `cited` without the draft's excerpts, then a second render merges them. The suppression hides the dependency on `kept` and `setCited`.
- **Refactor direction**: Seed the parent's `cited` state from the saved draft where that state is created (a lazy useState initializer that reads `composerDrafts.load(draftKey(project, session))`), so the Composer does not write its parent's state after mount. Then drop the effect and its biome-ignore.
- **Severity & priority**: Low · priority 22 · confidence 0.6
- **Status**: declined: behaviour change

### `r2-state-daemon-1` — Mutable global (thread-local memo) with a manual reset at only one entry point

- **Category**: State management
- **Pattern**: Mutable global (thread-local memo) with a manual reset at only one entry point
- **Location**: crates/overlord/src/guard/facts.rs :: thread_local ASKED, forget, fetch_argv (lines 266-292); crates/overlord/src/guard/check.rs :: check (line 94), launches (lines 177-198)
- **Evidence**: `thread_local! static ASKED: RefCell<HashMap<Vec<String>, Option<Facts>>>` memoises overlordd's answers to the guard's fact questions for the life of the thread. `fetch_argv` returns a stored answer whenever one exists, and only an explicit `facts::forget()` clears the map. `guard::check::check` calls `super::facts::forget()` as its first statement (check.rs:94) so that a process running check after check does not read an earlier call's facts. The sibling entry point `guard::check::launches` builds the same `HostProbe` and runs `overlord_core::guard::builds::launches` → `check_bash`, which can reach the probe's fact methods (`owner`, `protected_push`, `renumber_push`, `protected_branches` at host.rs:511-544, all backed by `facts::fetch`). It never calls `forget()`. The cache scope, which is the thread, is not tied to the request scope, which is one call, and correctness depends on every entry point remembering a reset. The per-call state already exists: `Cells` and `HostProbe::new(env, exec, key, &cells.rc)` are created fresh for every request.
- **Verification**: The finding is accurate. `ASKED` is a `thread_local` memo (guard/facts.rs:267-270) that only `forget()` clears (facts.rs:273-275). `check` calls `forget()` first (check.rs:94), but `launches` (check.rs:177-198) builds a `HostProbe` and never calls it. The only production callers are CLI verbs in cli/guard.rs:22, and each runs one request per process, so a stale-fact failure is unlikely today. The defect is a latent scoping hazard, which makes it low severity.
- **Impact**: Any new or existing guard entry point that does not call `forget()` first can answer from facts read for an earlier call on the same thread, for example a blocking-pool thread that runs verbs back to back. Tests also have to know about the hidden thread-local to stay isolated.
- **Refactor direction**: Move the memo into the per-call probe: give `HostProbe` a `RefCell<HashMap<Vec<String>, Option<Facts>>>` field next to `scan_warning` and pass it to `facts::fetch`/`fetch_protected` (or make them `HostProbe` methods). Then delete `ASKED` and `forget()`. Each request gets its own cache by construction, and `check` and `launches` behave the same way.
- **Severity & priority**: Low · priority 22 · confidence 0.65
- **Status**: deferred: github-app-overlordd (guard/facts.rs)

### `r2-state-rustlib-2` — Thread-local budget silently changes a public function's behaviour and makes its argument dead when nested

- **Category**: State management
- **Pattern**: Thread-local budget silently changes a public function's behaviour and makes its argument dead when nested
- **Location**: crates/overlord-core/src/guard/shell.rs: thread_local BUDGET (l.249-252), parse (l.281-331), tick/clock/deeper (l.334-375); nested calls at l.815, 1156, 1331
- **Evidence**: `pub fn parse(text, limits)` first checks BUDGET.with_borrow(Option::is_some) (l.282). When a parse is already running on the thread, it ignores `limits` entirely and shares the outer budget (l.282-285). The nested callers are all inside Reader (l.815 array assignment, l.1156, l.1331), and each passes ParseLimits::default() that is never read. Reader already carries per-parse state as fields (options, commands, functions, in_function; l.446-451), so a budget field fits beside them. The same function also behaves differently by thread: the top-level path spawns a guard-parse thread with a 64 MiB stack (l.311-319), while the nested path runs inline.
- **Verification**: `parse(text, limits)` checks the thread-local `BUDGET` first and, when a parse is already running, ignores `limits` and only calls `deeper()` and `read(text)` (shell.rs:281-285). The three nested callers inside `Reader` all pass a `ParseLimits::default()` that is never read (shell.rs:815, 1156, 1331-1333). The doc comment at shell.rs:276-280 states that a nested parse shares its parent's budget, so the behaviour is intended. What is wrong is only the API shape: the `limits` argument is dead on that path. Low-severity friction, no runtime risk.
- **Impact**: A caller reading parse(text, limits) cannot tell from the signature whether its limits apply. The answer depends on hidden per-thread state that an RAII guard (Installed/Nested Drop) sets and clears. A future caller that passes tighter limits from inside the reader gets no effect and no error.
- **Refactor direction**: Split the entry points: keep `parse(text, limits)` as the top-level call that installs the budget, and give Reader a `&RefCell<Budget>` (or `&mut Budget`) field. Nested reads then call a private `read_nested(text, &budget)` without a ParseLimits argument, and tick/clock/deeper take the budget explicitly instead of reading BUDGET.
- **Severity & priority**: Low · priority 22 · confidence 0.55
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-arch-orch-4` — Compatibility re-export shim with alias: ticket/session lookups exposed under a second name from merge::slots

- **Category**: Architecture coherence
- **Pattern**: Compatibility re-export shim with alias: ticket/session lookups exposed under a second name from merge::slots
- **Location**: crates/overlord/src/merge/slots/mod.rs:38-42
- **Evidence**: `pub use crate::store::sessions::orchestrator_name; pub use crate::store::tickets::{ticket_id_of, ticket_session_of, ticket_slug_of as slug_of_ticket};` with the comment 'these paths stay because the guard and cli/merge.rs import them here'. Users: cli/merge.rs:34,78 (slug_of_ticket), guard/facts.rs:17, merge/land.rs:559 — all off-limits.
- **Verification**: slots/mod.rs:38-42 re-exports the store lookups and aliases ticket_slug_of as slug_of_ticket. The callers are cli/merge.rs:36,64,78, guard/facts.rs:17,198 and merge/land.rs:559 (orchestrator_name). All three files are held by github-app-overlordd, so the re-exports cannot be removed without editing them.
- **Impact**: One concept (a ticket's slug) has two names (ticket_slug_of / slug_of_ticket) and store ownership leaks back through merge, so readers cannot tell which module owns ticket lookups (round-1 arch-orch-2 only partly fixed).
- **Refactor direction**: Point cli/merge.rs, guard/facts.rs and merge/land.rs at crate::store::{tickets,sessions} directly and delete the re-exports.
- **Severity & priority**: Low · priority 20 · confidence 0.8
- **Status**: deferred: github-app-overlordd (cli/merge.rs, guard/facts.rs, merge/land.rs import the re-exports)

### `r2-clarity-daemon-3` — Misleading/cryptic name: session_files `fields()` returns the nested message object, bound as `f` in some callers and `m` in others

- **Category**: Code clarity
- **Pattern**: Misleading/cryptic name: session_files `fields()` returns the nested message object, bound as `f` in some callers and `m` in others
- **Location**: crates/overlord/src/session_files/entry.rs:122-124 (fn fields), bindings at 186, 213 (`f`), 289, 462 (`m`), params `f: &Entry` at 127, 132, 174 and `m: &Entry` at 389, 409; crates/overlord/src/session_files/tools.rs:65 (`m`), 126 (`f`)
- **Evidence**: `fields(e)` returns `e["message"]` when it is an object, else `e` itself; its doc says 'The message object', but the name says 'fields' and the return type is the same `Entry` alias as the line, so the line and its message are indistinguishable in signatures. Round 1 (clarity-daemon-6) asked for one binding name; the store/tickets.rs and prompts/store.rs parts were fixed, this part is still present with both `f` and `m` for the same call's result.
- **Verification**: session_files/entry.rs:122 `fields(e) -> &Entry` returns the message object, which its own doc calls "The message object". Its result is bound as `f` (186, 213; tools.rs:126) and as `m` (289, 462; tools.rs:65), and the helper parameters mix `f: &Entry` (127, 132, 174) with `m: &Entry` (389, 409). Renaming it means updating the imports in memory/corpus.rs, swarm/hung.rs and swarm/panel_read.rs, none of which is held.
- **Impact**: Readers must open fields() to learn which object a helper's `&Entry` parameter is (the line or its message), and the two single-letter names suggest two different things.
- **Refactor direction**: Rename fields to message_of (or turn_message) and use one binding name, e.g. `message`, for its result and for the parameters of has_stop_reason, provider_error, status_of, collect_progress_calls and content_of.
- **Severity & priority**: Low · priority 20 · confidence 0.85
- **Status**: fixed

### `r2-complex-orch-12` — Long function mixing validation, setup, and two strategies

- **Category**: Appropriate complexity
- **Pattern**: Long function mixing validation, setup, and two strategies
- **Location**: crates/overlord/src/swarm/worktree.rs:349-445 (fn ticket_worktree)
- **Evidence**: ~93 logic lines, 15 decisions, 5 params; sequential: slug check, settings read, lock, path derivation, in-checkout guard, default branch, branch-exists check, a match on custom command vs `git worktree add` (the command arm 25 lines with nested match + two rollback calls), remote tracking with a discard on failure.
- **Verification**: In swarm/worktree.rs:349-445, `ticket_worktree` runs validation, settings, lock, path guard, branch-exists check and then a `match command` with the git-add arm at 391-404 and the custom-command arm at 405-432, which has its own take_back/drop_branch rollback. With a cyclomatic complexity of about 15 (not above 15), it sits at low. Extracting the two strategies is safe because worktree.rs is not held.
- **Impact**: The two creation strategies and their different rollback rules sit in one match arm pair, so a change to one rereads both.
- **Refactor direction**: Extract `add_with_git(...)` and `add_with_command(...)` returning the path, and `refuse_existing_branch(...)`; ticket_worktree = validate -> create -> track.
- **Severity & priority**: Low · priority 20 · confidence 0.65
- **Status**: fixed

### `r2-complex-rustlib-4` — Long function with a data-clump parameter list (7 params) and a table-in-code match

- **Category**: Appropriate complexity
- **Pattern**: Long function with a data-clump parameter list (7 params) and a table-in-code match
- **Location**: crates/overlord-core/src/ticket_history.rs: fn slot_event_entry (l.289-405) and fn merge_event_entry (l.243-287)
- **Evidence**: slot_event_entry has 7 parameters (ts, kind, detail, slot_no, repo, pr, source) and ~115 code lines. About 15 arms each build `(Kind::MergeTicket, Tier::Routine, format!(...))`, and most differ only in the format string. merge_event_entry has 6 parameters and the same arm shape. Tier is Routine in nearly every arm.
- **Verification**: slot_event_entry (ticket_history.rs:289-~400) does take 7 loose params, and about 16 arms repeat `(Kind::MergeTicket, Tier::…, format!)`. But it has a single production caller (merge/slots/rows.rs:461), it is a plain mapping table, and it stays under clippy's too_many_arguments threshold. The finding also wrongly cites overlord-db/src/history.rs:214, which calls merge_event_entry. This is friction, not a measured maintenance cost.
- **Impact**: The parameter count (over 6) makes call sites at overlord-db/src/history.rs:214 and merge/slots/rows.rs:461 easy to misorder, since ts/kind/detail/repo are loose strings and numbers. Two functions repeat the (kind, tier, text) tuple construction.
- **Refactor direction**: Pass a `MergeEvent { ts, kind, detail, source }` value (or a `SlotEvent`) instead of loose params. Make the arms return only `(Tier, String)`, and wrap with `Kind::MergeTicket` once for the common case, so the match shrinks to one line per event.
- **Severity & priority**: Low · priority 20 · confidence 0.6
- **Status**: partly fixed: the parameter struct declined

### `r2-complex-rustlib-9` — Function does 4 unrelated checks in sequence with 5 params and nesting 5

- **Category**: Appropriate complexity
- **Pattern**: Function does 4 unrelated checks in sequence with 5 params and nesting 5
- **Location**: crates/overlord-core/src/guard/rules/tools.rs: fn tool_verdict (l.145-225); also crates/overlord-core/src/guard/mod.rs: fn check_code (l.492)
- **Evidence**: tool_verdict: ~83 lines, ~22 decision points, 5 parameters (tool, input, cwd, probe, who). It does MCP-action, git-control writes, github pr_push/pr_create branch protection, and session-host path reach in one body. The github branch computes `branch` and `protected_branch` and then uses `branch` only when `op == pr_push`, although pr_create goes through the same probe calls. check_code takes 6 parameters.
- **Verification**: tools.rs:145-225 holds four sequential checks in one body with five parameters. In the github block (l.182-207), `pr_create` still runs probe.branch, probe.config and protected_set, but only `pr_push` can hit (l.198). The tests at l.330-335 confirm `pr_create` always returns None. The module doc at l.3-4 says this mirrors the TS port on purpose. Splitting the body into per-rule helpers is safe. Returning early for `pr_create` is not: a probe error (`?`) would no longer propagate on that path.
- **Impact**: The github block makes two probe calls (branch config, protected set) for pr_create that can never produce a hit, because only pr_push is refused. It also hides the real condition.
- **Refactor direction**: Split into `mcp_hit`, `git_control_write_hit`, `github_push_hit`, `host_reach_hit`, and chain them with `.or_else`. In the github one, return early `if op != Some("pr_push")` before probing, keeping the result (None) for pr_create.
- **Severity & priority**: Low · priority 20 · confidence 0.6
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-complex-web-11` — Long list row/dialog components with many conditionals

- **Category**: Appropriate complexity
- **Pattern**: Long list row/dialog components with many conditionals
- **Location**: web/src/features/settings/PluginsPane.tsx: PluginRow (114-245); web/src/features/processes/RowActions.tsx: RowActions (59-238); web/src/features/plugins/PluginFrame.tsx: Screen (171-346); web/src/features/chat/ModelPicker.tsx: ModelPicker (184-421, 13 props); web/src/features/inbox/InboxPage.tsx: InboxPage (106-313)
- **Evidence**: Each is 130-240 lines with est. CC 23-30 for PluginRow/RowActions/Screen and 10-13 params for ModelPicker/InboxPage.
- **Verification**: The cited ranges match the code: PluginRow at PluginsPane.tsx:114-245, RowActions at RowActions.tsx:59-238, ModelPicker at ModelPicker.tsx:184-421 and InboxPage at InboxPage.tsx:106-313. These are long components, but the complexity figures are estimates I did not verify, so this stays low.
- **Impact**: Review and change cost is high for each; the branching mixes state derivation with presentation.
- **Refactor direction**: Split derivations into pure helpers returning a view model and render from it; split action groups into sub-components.
- **Severity & priority**: Low · priority 20 · confidence 0.55
- **Status**: declined: not cheap

### `r2-design-orch-6` — Duplicated logic (DRY): minutes-to-seconds conversion written three ways in the merge/swarm code

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): minutes-to-seconds conversion written three ways in the merge/swarm code
- **Location**: crates/overlord/src/merge/ladder.rs minutes_as_seconds (L108-117); crates/overlord/src/merge/slots/transitions.rs minutes_to_seconds (L16-20); crates/overlord/src/swarm/self_close.rs (L66)
- **Evidence**: ladder.rs converts with `minutes as f64 * 60.0` under a clippy expect; slots/transitions.rs converts with `i32::try_from(minutes).map(|m| f64::from(m) * 60.0)` refusing overflow; self_close.rs:66 inlines `f64::from(i32::try_from(minutes).unwrap_or(i32::MAX)) * 60.0` saturating. Three behaviours (lossy cast, refuse, saturate) for the same unit conversion of a stored minutes setting.
- **Verification**: The same minutes-to-seconds conversion has three overflow policies. ladder.rs:108-117 uses a lossy `as f64`, slots/transitions.rs:16-20 refuses a value past i32, and self_close.rs:66 saturates to i32::MAX. The windows are small stored settings, so this is an inconsistency, not a failure risk. The finding's suggested fix (one helper with an explicit policy) preserves behaviour.
- **Impact**: Out-of-range stored windows are handled differently depending on which subsystem reads them, and each new window setting picks a fourth spelling.
- **Refactor direction**: Keep one `minutes_to_seconds` (crate-visible, in merge/slots/transitions.rs or a small time util) with an explicit overflow policy per caller (refuse vs clamp) as an argument or two named functions; use it in ladder.rs and self_close.rs.
- **Severity & priority**: Low · priority 20 · confidence 0.75
- **Status**: partly fixed: documented, not unified

### `r2-clarity-web-4` — Cryptic single-letter name with two meanings

- **Category**: Code clarity
- **Pattern**: Cryptic single-letter name with two meanings
- **Location**: web/src/features/usage/ForecastPlot.tsx:90, 141, 168, 205, 265, 323 (g: Geometry, 27 `g.` reads); web/src/features/usage/UsageForecast.tsx:62 (g = geometry(...)); web/src/features/chat/navigator/looks.ts:41 (Scene.g: CanvasRenderingContext2D, 20 `g.` reads); web/src/features/chat/navigator/Minimap.tsx:271 (g = el.getContext("2d")); also web/src/features/settings/SectionPane.tsx:29 (Count({ n })), web/src/features/workspace/Alerts.tsx:93 (alert: a)
- **Evidence**: `g` is a component prop and a type field, not a loop index. In the usage plot it is the chart Geometry (with x/y scale functions); in the chat minimap it is the 2D canvas context. Both are drawing code, so `g.` reads alike (`g.x(at)` vs `g.fillRect(...)`). SectionPane's Count takes `n` and AlertRow renames its clear `alert` prop to `a`.
- **Verification**: `g` is a Geometry prop in ForecastPlot.tsx (:30, 62, 90, 141, 168, 205). It is a CanvasRenderingContext2D in looks.ts:41 (Scene.g) and Minimap.tsx:271. Other single-letter names: SectionPane.tsx:29 `Count({ n })` and Alerts.tsx:93 `alert: a`. Cosmetic, fixed with LSP renames.
- **Impact**: A reader moving between the two drawing modules cannot tell from `g.` whether it is a coordinate mapper or a canvas; prop-level single letters break the slice's explicit-name convention that agents search by.
- **Refactor direction**: Rename the Geometry prop/locals to `geometry` and Scene.g / the Minimap local to `context` (or `ctx2d`); Count's `n` to `count`; drop the `alert: a` alias. LSP renames.
- **Severity & priority**: Low · priority 18 · confidence 0.7
- **Status**: fixed

### `r2-complex-daemon-10` — Long aggregation function

- **Category**: Appropriate complexity
- **Pattern**: Long aggregation function
- **Location**: crates/overlord/src/secrets/inventory.rs:152-247 inventory
- **Evidence**: 96 lines, 12 branches, four independent accumulations (MCP refs, overlord secrets, marketplace tokens, wildcard servers) each pushing near-identical `UsedBy` literals into the same map, then rotated_by, rows and a 14-field SecretInfo built inside a closure.
- **Verification**: inventory (secrets/inventory.rs:152-247) is about 96 lines. It fills `used` from three sources (MCP refs at line 156, OVERLORD_SECRETS at line 173, marketplace tokens at line 187), each with its own UsedBy literal, then builds wide/rotated_by/rows inline. The literals differ in every field, so this is a long assembly function more than true duplication; low severity is right, and extracting the helpers preserves behaviour.
- **Impact**: Each source of 'used by' is a copy of the 6-field struct literal; adding a source copies another block.
- **Refactor direction**: Extract `used_by_map(db, env) -> BTreeMap`, `wide_servers(refs)`, `rotated_by(store)`; keep `inventory` as assembly.
- **Severity & priority**: Low · priority 18 · confidence 0.6
- **Status**: fixed

### `r2-complex-rustlib-10` — Event fold with row-literal duplication across arms

- **Category**: Appropriate complexity
- **Pattern**: Event fold with row-literal duplication across arms
- **Location**: crates/overlord-db/src/state/upgrade_fold.rs: fn command (l.157-225)
- **Evidence**: ~83 lines, ~19 decision points, nesting 5. The Armed and Requested arms each spell the same 10-key `fresh_row([...])` literal with only five values different. Cancelled and Failed arms duplicate the `filter(is_open)` + two inserts.
- **Verification**: upgrade_fold.rs:157-225: the Armed arm (l.167-178) and the Requested arm (l.186-197) each spell the same 10-key fresh_row literal. Cancelled and Failed (l.217-228) repeat the filter(is_open) plus two inserts. The impact is overstated: fresh_row takes `[(&str, Value); 10]` (l.148), so a missing key fails to compile and only a misspelled key would slip through. The function also mirrors the old SQL guards on purpose (doc l.156).
- **Impact**: Adding a column means editing two 10-entry literals in lockstep, and a missed key gives a malformed row.
- **Refactor direction**: Build one `blank_row(id, target, installed)` and set the differing keys per arm, or make `fresh_row` take the key defaults from one const. Extract `close_open(next, outcome, ts)` for the Cancelled/Failed arms.
- **Severity & priority**: Low · priority 18 · confidence 0.55
- **Status**: fixed

### `r2-dead-daemon-2` — Unreferenced export

- **Category**: Dead code
- **Pattern**: Unreferenced export
- **Location**: crates/overlord/src/mesh.rs Mesh::with_timeouts (l.359-363) and the configurability of Timeouts (l.47-61)
- **Evidence**: rg -w with_timeouts crates web packages: only the definition at mesh.rs:360. Mesh::new sets timeouts: Timeouts::default() (l.352) and nothing else ever writes the field; no test calls with_timeouts either.
- **Verification**: Mesh::with_timeouts (mesh.rs:359-363) is the only writer of `timeouts` besides Mesh::new's Timeouts::default() (:352), and grep finds no caller anywhere, tests included. That leaves the pub Timeouts struct (:48-61) with no reachable configurability.
- **Impact**: The builder suggests callers tune handshake/receipt timeouts; none does, so the pub Timeouts struct is configuration nobody can reach.
- **Refactor direction**: Remove with_timeouts; keep the defaults as two consts (or keep Timeouts private) read by Mesh.
- **Severity & priority**: Low · priority 18 · confidence 0.9
- **Status**: fixed

### `r2-dead-rustlib-1` — Unreferenced exported type

- **Category**: Dead code
- **Pattern**: Unreferenced exported type
- **Location**: crates/overlord-core/src/guard/mod.rs:GitCall (lines 320-325)
- **Evidence**: pub struct GitCall { sub, args } with derives; `rg -w GitCall crates/ packages/ web/src` returns only its definition. The same shape lives inline in Run::Git { sub, args, cwd }.
- **Verification**: crates/overlord-core/src/guard/mod.rs:320-325 defines `pub struct GitCall { sub, args }`. A word-boundary search of crates/, packages/ and web/src finds only that definition, so nothing constructs or names it, while Run::Git carries the same shape inline. guard/mod.rs is lifted from the off-limits list and is not in held-files.tsv.
- **Impact**: A public type that suggests a git-call abstraction nothing uses; readers look for its consumers and duplicate shape with Run::Git invites divergence.
- **Refactor direction**: Delete GitCall.
- **Severity & priority**: Low · priority 18 · confidence 0.9
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-design-orch-4` — Unnecessary indirection (KISS): transaction wrapper reachable only through a compatibility alias

- **Category**: Design principle adherence
- **Pattern**: Unnecessary indirection (KISS): transaction wrapper reachable only through a compatibility alias
- **Location**: crates/overlord/src/merge/train.rs ensure_train_for_slot (L1119-1122) and `pub use ensure_train_for_slot as train_for_slot` (L1124-1125)
- **Evidence**: `ensure_train_for_slot` only does `db.tx(|_| ensure_train_of_slot(..))`; it has no caller under its own name. Its single user is cli/merge.rs:1146 via the alias `train_for_slot`, documented as 'The name cli/merge.rs calls ensure_train_for_slot by, until that file is free to edit'. So one concept carries three names (ensure_train_of_slot, ensure_train_for_slot, train_for_slot) that differ by a preposition and an alias.
- **Verification**: train.rs:1120-1125 holds ensure_train_for_slot, which is just db.tx over ensure_train_of_slot, plus the alias `train_for_slot`. The alias's only caller is cli/merge.rs:1146. cli/merge.rs is held by github-app-overlordd (held-files.tsv), so the fix is deferred: github-app-overlordd.
- **Impact**: Readers must work out that `_of_` runs inside the caller's transaction and `_for_` opens its own, and follow an alias to find the only call site.
- **Refactor direction**: When cli/merge.rs is free: call `db.tx(|_| ensure_train_of_slot(..))` (or a clearly named `ensure_train_of_slot_tx`) at cli/merge.rs:1146 and delete both ensure_train_for_slot and the alias.
- **Severity & priority**: Low · priority 18 · confidence 0.9
- **Status**: deferred: github-app-overlordd (cli/merge.rs)

### `r2-react-core-4` — RC-04 null-input reset in a layout Effect, the pattern round 1 removed from useWidth

- **Category**: react-core
- **Pattern**: RC-04 null-input reset in a layout Effect, the pattern round 1 removed from useWidth
- **Location**: web/src/features/cats/CatStripGate.tsx:67-71
- **Evidence**: `useLayoutEffect(() => { if (anchor === null) { setTop(null); return; } ... }, [anchor]);`. lib/useWidth.ts was refactored in round 1 to keep the measurement with its element (`measured.el === el ? measured.width : null`) and drop the null-branch setter. CatStripGate still resets from the Effect.
- **Verification**: web/src/features/cats/CatStripGate.tsx:66-71 (useFloorTop) calls `setTop(null)` inside a `useLayoutEffect` when the anchor is null. lib/useWidth.ts stores the measurement with its element and returns `measured.el === el ? ... : null`, so the two measuring hooks follow different conventions. The cost is one extra synchronous render that is never painted, so the impact is minor.
- **Impact**: One extra render whenever the anchor detaches. Two hooks measure an element with two different conventions.
- **Refactor direction**: Keep `{ anchor, top }` in state and return `held.anchor === anchor ? held.top : null`, as useWidth does, or call `useWidth`'s sibling pattern directly. Then delete the `setTop(null)` branch.
- **Severity & priority**: Low · priority 18 · confidence 0.7
- **Status**: fixed

### `r2-react-tooling-3` — Rule 5: unchecked `as` casts narrowing UI component string values to literal unions, repeated per call site

- **Category**: react-tooling
- **Pattern**: Rule 5: unchecked `as` casts narrowing UI component string values to literal unions, repeated per call site
- **Location**: web/src/features/brief/Pinned.tsx:203; web/src/features/memory/MemoryPage.tsx:272; web/src/features/prompts/SessionPromptTab.tsx:106; web/src/features/settings/ScheduleBuilder.tsx:213 and :395; web/src/features/settings/ScheduleEditor.tsx:65; web/src/features/settings/roles/RolesPane.tsx:297
- **Evidence**: Seven `onValueChange` handlers cast the Base UI value straight into a domain union: `next[0] as ShownKind | undefined`, `next[0] as RangeId | undefined`, `next[0] as Shown | undefined`, `mode as Mode`, `next as PresetId`, `tab as EditorTab`, `v as View`. No guard checks membership; the cast asserts it.
- **Verification**: All seven unchecked casts exist as cited: Pinned.tsx:203, MemoryPage.tsx:272, SessionPromptTab.tsx:106, ScheduleBuilder.tsx:213 and :395, ScheduleEditor.tsx:65, RolesPane.tsx:297. The risk is small in practice because the item values come from the same const sources (e.g. ScheduleBuilder builds its items from `MODES.map`, :204). Still, a shared membership guard would replace a repeated unchecked assertion without changing behaviour for valid values.
- **Impact**: A renamed or removed option (or a value from a stale item list) flows into state typed as a valid union member, and downstream exhaustive switches see an impossible value; the compiler was told to stop checking at exactly the point where markup and type can drift.
- **Refactor direction**: Add one shared guard, e.g. `oneOf<T extends string>(values: readonly T[], v: unknown): T | undefined`, with each union backed by an `as const` array of its values, and replace each cast by `oneOf(VALUES, next[0]) ?? fallback`. Same behaviour for valid values, a checked fallback for anything else.
- **Severity & priority**: Low · priority 18 · confidence 0.6
- **Status**: fixed

### `r2-dead-daemon-6` — Unreferenced export

- **Category**: Dead code
- **Pattern**: Unreferenced export
- **Location**: crates/overlord/src/watcher/calibration.rs Ticket::phases (l.89-110)
- **Evidence**: rg 'phases\(\)' crates: only the inline test at calibration.rs:608. Ticket is Serialize, so the method never reaches the JSON; examples/progress_extract.rs uses share_after/elapsed_at/elapsed_at_milestone but not phases, although its header doc (l.4-5) says each row carries 'its phases'.
- **Verification**: Ticket::phases (watcher/calibration.rs:89-110) is called only from the inline test at :608. examples/progress_extract.rs:5 says each row carries 'its phases', yet nothing in that example mentions phase apart from that doc line, so the doc promises output the tool does not produce.
- **Impact**: Dead method plus a doc in the extraction tool that promises output it does not produce.
- **Refactor direction**: Delete phases and its assertion, and drop 'and its phases' from progress_extract.rs's doc (or actually emit phases if the report needs them).
- **Severity & priority**: Low · priority 16 · confidence 0.85
- **Status**: fixed

### `r2-clarity-daemon-4` — Cryptic names: single-letter parameters for domain values in supervisor stagnation helpers

- **Category**: Code clarity
- **Pattern**: Cryptic names: single-letter parameters for domain values in supervisor stagnation helpers
- **Location**: crates/overlord/src/supervisor/stagnation.rs:323 detail(v: &Verdict), 361 diagnostic(v: &Verdict), 405 body(v: &Verdict), 620 newest_artifact(d: &StagnationDeps), 755 check(d: &StagnationDeps), 947 clear_recovered(d: &StagnationDeps); crates/overlord/src/supervisor/tickets.rs:376-525 (r: &Row in derive, nudge_wanted, nudge_due, stuck_due, blocked_due, ci_red_due, ticket)
- **Evidence**: The public stagnation entry point `check(d)` and its helpers name the dependency bundle `d` and the verdict `v`; supervisor/tickets.rs renamed the round-1 `g`/`d` parameters to `reading`/`derived` but kept `r: &Row` across seven functions in the same signatures, so `r` sits next to the spelled-out names.
- **Verification**: supervisor/stagnation.rs has `detail(v: &Verdict)` at 323, `diagnostic(v: &Verdict)` at 361, `body(v: &Verdict)` at 405 and `clear_recovered(d: &StagnationDeps)` at 947. supervisor/tickets.rs keeps `r: &Row` at 376, 416, 427, 448, 477, 494 and 525 alongside the already spelled-out `reading` and `derived` parameters. This is pure naming friction; parameter renames do not touch any caller.
- **Impact**: Minor comprehension friction in the supervisor's due logic; inconsistent with the renames round 1 already applied in the same file.
- **Refactor direction**: Rename `d` to `deps`, `v` to `verdict`, and `r: &Row` to `row` (or `ticket_row`).
- **Severity & priority**: Low · priority 15 · confidence 0.85
- **Status**: fixed

### `r2-clarity-rustlib-5` — Inconsistent terminology: `Trace` and `Seen` for the same run record

- **Category**: Code clarity
- **Pattern**: Inconsistent terminology: `Trace` and `Seen` for the same run record
- **Location**: crates/overlord-core/src/guard/rules/context.rs:242-262 (struct Seen, from_trace, into_trace), Ctx::seen (213); crates/overlord-core/src/guard/mod.rs (Trace)
- **Evidence**: Seen's doc says it is 'A `Trace` as the contexts of one check share it': it holds the same `runs` and `policy` as `Trace`, converts to and from it, and the Ctx field doc calls it 'Where each run is recorded and the policy that reads it'. The function writing into it is `record`. Three words (trace, seen, record) for one concept.
- **Verification**: context.rs:242-262 defines `Seen` with the doc 'A `Trace` as the contexts of one check share it'. It holds the trace's runs and policy and converts via from_trace/into_trace (used at guard/mod.rs:461,501), and the Ctx field is named `seen` (context.rs:215). Calling one record trace, seen and record is minor terminology drift, so low. The rename is behaviour-preserving, but renaming the field to `trace` would sit next to existing `trace` locals in mod.rs, so SharedTrace or a field name like `shared_trace` is safer.
- **Impact**: A reader looking for where runs are traced has to learn that `seen` is the trace; minor comprehension friction.
- **Refactor direction**: Rename `Seen` to `SharedTrace` and the `Ctx::seen` field to `trace`.
- **Severity & priority**: Low · priority 15 · confidence 0.6
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-complex-daemon-11` — Long function, 6 params, many branches

- **Category**: Appropriate complexity
- **Pattern**: Long function, 6 params, many branches
- **Location**: crates/overlord/src/watch429/sources.rs:287-391 mac_sightings; crates/overlord/src/orchestrator/keep.rs:76-146 keep_standing; crates/overlord/src/supervisor/incidents.rs:140-210 record; crates/overlord/src/cron/run.rs:107-179 scheduled_run
- **Evidence**: mac_sightings 105 lines/13 branches with nested closure mapping; keep_standing 71 lines, 16 branches, nesting 5, 5 params; incidents::record 71 lines, 6 params; scheduled_run 73 lines, 20 branches with phase derivation in a trailing if/else chain.
- **Verification**: All four functions are long. mac_sightings runs from watch429/sources.rs:287 to 391. keep_standing (orchestrator/keep.rs:76-146) takes 6 params, not 5. incidents::record (supervisor/incidents.rs:140-210) is long but its branches are mostly flat SQL arms. scheduled_run (cron/run.rs:107-179) is a linear early-return phase ladder with about 12-15 decision points, not 20. Several metrics are inflated, but extracting the decision logic is a valid low-severity refactor.
- **Impact**: Each exceeds the 30-line / CC 15 guideline; the decision and the effect are interleaved so unit tests need full fixtures.
- **Refactor direction**: Extract pure decision functions (what to keep / which phase / which sighting) from the effectful read/write steps.
- **Severity & priority**: Low · priority 15 · confidence 0.5
- **Status**: fixed

### `r2-dead-daemon-3` — Unreferenced export / unreachable variant in production

- **Category**: Dead code
- **Pattern**: Unreferenced export / unreachable variant in production
- **Location**: crates/overlord/src/config/row.rs When::is_not (l.438-443), WhenTest::IsNot (l.426-427) and its match arm in visible_rows (l.748)
- **Evidence**: rg -w is_not: definition only. WhenTest::IsNot is constructed only in src/tests/config_settings.rs:163; the one production `when` uses When::is (single production When::is( call). No web/packages code reads an `isNot` key.
- **Verification**: When::is_not (config/row.rs:438-443) has no caller. Production rows are built only through When::is (config/stored.rs:1754), and WhenTest::IsNot is constructed only in tests/config_settings.rs:163; no web/src or packages/core code reads `isNot`. Deleting is_not is safe. Dropping the IsNot variant and the `isNot` schema branch (:388-409) would change the generated openapi.json/packages/api contract, which needs a regeneration step.
- **Impact**: An unused visibility mode (constructor, variant, match arm, and the hand-written `isNot` schema branch at l.388-409) is kept alive only by a test.
- **Refactor direction**: Delete is_not; if no row will use isNot, drop the IsNot variant, its arm and the `isNot` schema branch together with the test that builds it.
- **Severity & priority**: Low · priority 15 · confidence 0.8
- **Status**: fixed

### `r2-dead-orch-4` — Rename aliases kept for held files

- **Category**: Dead code
- **Pattern**: Rename aliases kept for held files
- **Location**: crates/overlord/src/swarm/worktree.rs l.343 (`ticket_branch as subject_branch`); crates/overlord/src/merge/train.rs l.1124-1125 (`ensure_train_for_slot as train_for_slot`)
- **Evidence**: subject_branch is used only by cli/merge.rs:386 and swarm/pr_facts.rs:33/162. train_for_slot is used only by cli/merge.rs:1146 ('The name `cli/merge.rs` calls [`ensure_train_for_slot`] by, until that file is free to edit'). Both of those files are held by github-app-overlordd. These aliases were introduced by round 1's subject-to-ticket rename.
- **Verification**: subject_branch is used only by cli/merge.rs:386 and swarm/pr_facts.rs:33/162. train_for_slot (train.rs:1125) is used only by cli/merge.rs:1146. Both of those files are held by github-app-overlordd.
- **Impact**: Each concept has two public names. The aliases are meant to be temporary but nothing tracks their removal.
- **Refactor direction**: Once cli/merge.rs and swarm/pr_facts.rs are free, switch them to ticket_branch and ensure_train_for_slot, then delete both `pub use … as` lines.
- **Severity & priority**: Low · priority 15 · confidence 0.9
- **Status**: deferred: github-app-overlordd (cli/merge.rs, swarm/pr_facts.rs)

### `r2-dead-rustlib-2` — Production API used only by tests

- **Category**: Dead code
- **Pattern**: Production API used only by tests
- **Location**: crates/overlord-db/src/lib.rs:Db::user_version (line 455)
- **Evidence**: pub fn user_version wraps read_user_version; `rg user_version` shows callers only in crates/overlord-db/src/tests/{connect,schema,migrate}.rs; no non-test caller in crates/ (production code uses the private read_user_version directly).
- **Verification**: crates/overlord-db/src/lib.rs:455 `pub fn user_version` only wraps the private read_user_version (lib.rs:117), which production code calls directly (lines 139, 179, 267). Every `.user_version()` call is in overlord-db/src/tests/{connect,migrate,schema}.rs, and no other crate calls it. Those tests sit inside the crate (`mod tests;` at line 508), so gating the method with #[cfg(test)] keeps them compiling. lib.rs is not held.
- **Impact**: Public method shipped solely as a test accessor, widening the Db surface.
- **Refactor direction**: Make it #[cfg(test)] or have tests query the pragma through a test helper; otherwise keep read_user_version only.
- **Severity & priority**: Low · priority 15 · confidence 0.85
- **Status**: fixed

### `r2-dead-web-3` — Near-orphan re-export module (second import path for one function)

- **Category**: Dead code
- **Pattern**: Near-orphan re-export module (second import path for one function)
- **Location**: web/src/lib/utils.ts (`export { cn } from "cn"`, line 1)
- **Evidence**: Its only importer is web/src/features/plugins/SandboxFrame.tsx:2 (`import { cn } from "@/lib/utils"`), while 135 files import the same function directly with `from "cn"` (rg -c 'from "cn"' web/src). web/components.json names @/lib/utils as the shadcn `utils` alias, but no vendored components/ui file imports it.
- **Verification**: web/src/features/plugins/SandboxFrame.tsx:2 is the only importer of `@/lib/utils`; the rest of web/src imports `cn` from "cn". However, web/components.json:17 names `@/lib/utils` as the shadcn CLI utils alias, so components the CLI adds later would import it. That is a live extension point.
- **Impact**: Two import paths for one helper; the re-export exists for a single file and makes it look like the project has its own utils module.
- **Refactor direction**: Change SandboxFrame.tsx to import cn from "cn" like every other file and delete web/src/lib/utils.ts; if the shadcn CLI alias must keep resolving, point components.json `utils` at the convention instead, or keep the file and note why with a comment.
- **Severity & priority**: Low · priority 15 · confidence 0.6
- **Status**: declined: kept on purpose — web/components.json's shadcn alias resolves `@/lib/utils`, so components the CLI adds import it (the file now says so)

### `r2-dead-web-5` — Unreferenced exported type and constant

- **Category**: Dead code
- **Pattern**: Unreferenced exported type and constant
- **Location**: web/src/components/page/PageHeader.tsx: HeaderEdge (line 21); web/src/features/reading/fonts.ts: FACES (line 35)
- **Evidence**: rg -w 'HeaderEdge' finds only PageHeader.tsx:21,29 (the type and the HeaderEdgeContext that uses it); rg -w 'FACES' finds only fonts.ts:35,58,61,66. No other file, test or story imports either.
- **Verification**: HeaderEdge appears only at PageHeader.tsx:21 and :29; consumers get its type through the exported HeaderEdgeContext. FACES appears only in fonts.ts (35, 58, 61, 66). No other module imports either.
- **Impact**: Minor: widens the API of a round-1 refactored module (components/page) and of the reading-font loader for no consumer.
- **Refactor direction**: Remove `export` from HeaderEdge and FACES.
- **Severity & priority**: Low · priority 15 · confidence 0.85
- **Status**: fixed

### `r2-design-rustlib-4` — Duplicated logic (DRY): identical `prefixed` helper in two rule modules

- **Category**: Design principle adherence
- **Pattern**: Duplicated logic (DRY): identical `prefixed` helper in two rule modules
- **Location**: crates/overlord-core/src/guard/rules/dispatch.rs :: prefixed (l.47-52); crates/overlord-core/src/guard/rules/gh.rs :: prefixed (l.35-39)
- **Evidence**: Both are the same 4-line body, `std::iter::once(head.to_owned()).chain(rest.iter().cloned()).collect()`, differing only in the parameter name (`rest` vs `args`). Both modules already share helpers from guard/rules/context.rs (e.g. `hit`, `compile`).
- **Verification**: dispatch.rs:48 and gh.rs:35 contain the same `once(head).chain(args).collect()` body and differ only in the parameter name. Both modules already import from rules/context.rs, so moving one copy there is a trivial, behaviour-preserving change.
- **Impact**: Minor: two copies of a shared helper inside one rule-table package. Readers looking for the helper find two definitions.
- **Refactor direction**: Move one `prefixed` into guard/rules/context.rs (or guard/argv.rs) as pub(crate) and import it in dispatch.rs and gh.rs.
- **Severity & priority**: Low · priority 15 · confidence 0.95
- **Status**: deferred: ticket held until the three guard tickets merge (guard-eval-remote-bypass, guard-launches-spends-push-yes, clean-transform-drift); coordinator: security first

### `r2-state-rustlib-3` — Ambient process input beside an explicit Env parameter

- **Category**: State management
- **Pattern**: Ambient process input beside an explicit Env parameter
- **Location**: crates/overlord-db/src/lib.rs: Db::open (l.340-378), the call `installed_exe(&std::env::current_exe()?)` at l.355
- **Evidence**: Db::open(path, env) resolves everything else through the `env: &Env` it is given (refuse_live, live_db_path(env), may_migrate(.., env), unsynced_in_tests). Whether it migrates also depends on std::env::current_exe(), read from the process at l.355 and passed as `code` to may_migrate. The pure decision may_migrate(path, code, live, env) (l.251) takes the executable path as a parameter, but the public Db::open gives no way to supply it.
- **Verification**: `Db::open` takes `env` but reads `std::env::current_exe()` itself (lib.rs:355) and passes the result to the pure `may_migrate(path, code, live, env)` (lib.rs:251). That executable path only matters when `path` is the live db (lib.rs:252-254). The live db is refused under `OVERLORD_UNDER_TEST` (state.rs:36-55), and `may_migrate` can already be tested on its own, so the testability cost is small. It is a minor ambient-input inconsistency. A behaviour-preserving fix is a new local entry point such as `open_with_code(path, env, code)`, with `open` delegating to it. That avoids touching the off-limits callers daemon/mod.rs and cli/mod.rs.
- **Impact**: Which binary opens the db decides whether a schema migration runs, but a caller or a test of Db::open cannot see or set that input. Exercising the migrate-or-require_schema branch through Db::open depends on which test binary happens to run.
- **Refactor direction**: Resolve the running executable once at the composition root, for example as a field on Env or as an explicit `code: &Path` argument to Db::open. Db::open then passes it straight to may_migrate, and current_exe() is read in one place outside the db crate.
- **Severity & priority**: Low · priority 15 · confidence 0.5
- **Status**: fixed

### `r2-complex-rustlib-11` — Deeply nested parse with repeated span/At boilerplate

- **Category**: Appropriate complexity
- **Pattern**: Deeply nested parse with repeated span/At boilerplate
- **Location**: crates/overlord-core/src/prompt_doc.rs: fn parse (l.367-443)
- **Evidence**: ~77 lines, nesting depth 7, two closures (`at`, `block`) and a for loop containing a map closure inside which `checked_body` is called with the same `At { source: text, span: &span }` struct literal three times.
- **Verification**: prompt_doc.rs:367-443: the same `At { source: text, span: &span }` literal appears three times (l.388, 406, 421), and each time it follows an `at(...)` destructure. The rule loop holds a map closure that builds Example with a nested checked_body call. The claimed depth of 7 counts struct-literal nesting, so control flow is shallower than stated. This is minor repetition with a cheap helper fix.
- **Impact**: The 7-level nesting makes the example-conversion path hard to follow; the same literal is repeated.
- **Refactor direction**: Add a helper `checked(text_src, spanned, what)` that does `at` + `At{..}` + checked_body; use it for blocks, rule bodies and examples. Extract `parse_rule(r, text, &rules)` for the loop body.
- **Severity & priority**: Low · priority 14 · confidence 0.6
- **Status**: fixed

### `r2-dead-daemon-5` — Unreferenced export

- **Category**: Dead code
- **Pattern**: Unreferenced export
- **Location**: crates/overlord/src/vocab.rs profile_title (l.343-350)
- **Evidence**: rg -w profile_title crates: definition, the inline test import (l.459) and assertion (l.540) only. Doc claims 'What the panel and the settings page call a profile' but no API route, daemon code or web code calls it.
- **Verification**: profile_title (vocab.rs:343-350) is referenced only by the inline test import (:459) and assertion (:540). Its doc says the panel and settings page call it, but no production Rust caller exists.
- **Impact**: Misleading doc plus a maintained, tested function nothing ships.
- **Refactor direction**: Delete profile_title and its inline test assertion.
- **Severity & priority**: Low · priority 14 · confidence 0.9
- **Status**: fixed

### `r2-dead-daemon-7` — Unreferenced export (test-only wrapper)

- **Category**: Dead code
- **Pattern**: Unreferenced export (test-only wrapper)
- **Location**: crates/overlord/src/footprint/scan.rs fingerprint_now (l.148-151)
- **Evidence**: rg -w fingerprint_now crates: definition and the inline tests at l.394-403 only. Production (footprint/analyse.rs:103) calls fingerprint(&files, &template) directly.
- **Verification**: fingerprint_now (footprint/scan.rs:148-151) is used only by the inline tests at :394-403. Production calls fingerprint(&files, &template) directly (footprint/analyse.rs:103), so the tests could call fingerprint(files, PROMPT) instead.
- **Impact**: A second entry point to fingerprint that production never takes; tests exercise the wrapper rather than the path analyse.rs uses.
- **Refactor direction**: Delete fingerprint_now; have the tests call fingerprint(files, PROMPT).
- **Severity & priority**: Low · priority 14 · confidence 0.9
- **Status**: fixed

### `r2-react-tooling-4` — Rule 5: double cast `as unknown as` at the DOM/HtmlParser port

- **Category**: react-tooling
- **Pattern**: Rule 5: double cast `as unknown as` at the DOM/HtmlParser port
- **Location**: web/src/htmlParser.ts:4-5 (browserHtmlParser)
- **Evidence**: `new DOMParser().parseFromString(html, "text/html").documentElement as unknown as HtmlElement;` — the only `as unknown as` in the web/src slice. HtmlElement (packages/core/src/asks/htmlParser.ts) is a structural subset of the DOM Element (localName, children, childNodes, getAttribute, hasAttribute, querySelector(All)).
- **Verification**: htmlParser.ts:5 is the only non-test `as unknown as` in web/src. HtmlElement (packages/core/src/asks/htmlParser.ts:12-21) is a structural subset of the DOM Element: Iterable children and childNodes, querySelector(All), getAttribute and hasAttribute. A plain type annotation should probably type-check [INFERENCE], and it would let the compiler check the port against the real browser type.
- **Impact**: The double cast turns off the one check that proves the browser Element satisfies the port parseForm.ts relies on: if the port grows a member the DOM lacks (or types it differently), ask-form parsing breaks at runtime with no compile error.
- **Refactor direction**: Annotate instead of casting (`const root: HtmlElement = doc.documentElement; return root;`); if tsc rejects it, adjust the HtmlElement interface (e.g. `Iterable<HtmlElement>` vs HTMLCollection) until the DOM type is assignable, so the port is checked against the real implementation.
- **Severity & priority**: Low · priority 14 · confidence 0.6
- **Status**: fixed

### `r2-clarity-web-7` — Magic numbers: unnamed hash constants and a repeated seed offset

- **Category**: Code clarity
- **Pattern**: Magic numbers: unnamed hash constants and a repeated seed offset
- **Location**: web/src/features/chat/navigator/looks.ts:57-65 (noise), :104 (i * 31 + w), :116 (lineFill, i + 977 twice)
- **Evidence**: noise() inlines 2166136261, 16777619, 1274126177 and 4294967296 with no name saying they are the FNV-1a offset basis/prime, a mixing multiplier and 2^32. lineFill uses the salt `977` twice in one expression and text() mixes `i * 31 + w`; nothing says these are stream separators that keep word widths and line lengths uncorrelated.
- **Verification**: noise() in looks.ts:58-65 inlines the FNV-1a constants 2166136261 and 16777619, the mixer 1274126177 and 2^32, with no names. `i * 31 + w` appears at :119 and `i + 977` twice at :127, all unexplained. The doc comment explains noise()'s purpose but not these constants. Naming them changes no behaviour.
- **Impact**: A reader cannot tell which numbers are algorithm constants that must not change and which are arbitrary salts, so tuning the minimap look risks breaking the hash.
- **Refactor direction**: Name FNV_OFFSET, FNV_PRIME, MIX, UINT32_RANGE, and LINE_SALT = 977 / WORD_STRIDE = 31, keeping values.
- **Severity & priority**: Low · priority 12 · confidence 0.6
- **Status**: fixed

### `r2-complex-web-12` — Large wide-props pages

- **Category**: Appropriate complexity
- **Pattern**: Large wide-props pages
- **Location**: web/src/features/settings/SettingsPage.tsx (281-373, 15 props); web/src/features/processes/ProcessesPage.tsx (140-291, 12 props); web/src/features/settings/roles/RolesPane.tsx (258-330, 12 props); web/src/features/shell/SidebarRailPanel.tsx (75-191, 12 props); web/src/features/sessions/TicketsPage.tsx (42-175, 11 props)
- **Evidence**: Each takes 11-15 destructured props, above the 4-parameter guideline.
- **Verification**: The ranges exist, but two are mislabelled. SettingsPage.tsx:281-373 is the inner Panes component, not SettingsPage itself (which is lines 50-76). RolesPane.tsx:258-330 is RolePage. Wide props on page and pane components that thread route state are mild friction, and grouping them is cosmetic.
- **Impact**: Callers must thread many values; props often travel together (view/onView, open/onOpenChange).
- **Refactor direction**: Group travelling props into value objects (e.g. `{view, onView}`, `{open, onOpenChange}`).
- **Severity & priority**: Low · priority 12 · confidence 0.45
- **Status**: declined: not cheap / cosmetic

### `r2-design-rustlib-5` — Speculative generality (YAGNI): one-variant table enum and an always-identical noun parameter

- **Category**: Design principle adherence
- **Pattern**: Speculative generality (YAGNI): one-variant table enum and an always-identical noun parameter
- **Location**: crates/overlord-db/src/ids.rs :: IdTable (l.41-53), NearTable::Id (l.55-69), find_id/require_id `table` and `noun` parameters (l.78-142)
- **Evidence**: `enum IdTable { Pins }` has one variant. Every production caller passes `IdTable::Pins` together with the noun "pin": api/routes/panel.rs:188 and cli/verbs.rs:299, 331, 352. NearTable has to wrap it (`NearTable::Id(IdTable)`) just to add `Subjects`. find_id builds its SQL with `format!` from `table.name()` to serve this one table.
- **Verification**: `enum IdTable { Pins }` (overlord-db/src/ids.rs:43) has a single variant. Every `require_id` caller passes `IdTable::Pins` and "pin" (cli/verbs.rs:299,331,352 and api/routes/panel.rs:188). `NearTable::Id(IdTable::Pins)` is used in swarm/which_id.rs:51. Collapsing these changes the `require_id` signature, which forces an edit to api/routes/panel.rs, and that file is off-limits.
- **Impact**: Callers carry two arguments that can only take one value. Readers have to trace an enum and a string-interpolated table name to learn that only `pins` is ever queried.
- **Refactor direction**: Name the one case directly: `require_pin_id(db, workspace, given)` / `find_pin_id`, with `pins` and "pin" inside. Collapse NearTable into two variants, `Pins` and `Subjects`. Bring the table enum back when a second id table appears.
- **Severity & priority**: Low · priority 12 · confidence 0.7
- **Status**: deferred: sec-session-isolation (api/routes/panel.rs)

### `r2-dead-daemon-4` — Unreferenced export

- **Category**: Dead code
- **Pattern**: Unreferenced export
- **Location**: crates/overlord/src/mimic/config.rs SETUP_DEFAULT_URL (l.25-26)
- **Evidence**: rg -w SETUP_DEFAULT_URL crates web packages: definition only. The doc says 'What the setup form offers first' but web/src has no reference to 8787 or to this constant; the literal is instead repeated in mimic/config.rs:65 and config/daemon.rs:693.
- **Verification**: SETUP_DEFAULT_URL (mimic/config.rs:26) appears only at its definition. The same literal is repeated at mimic/config.rs:65 and config/daemon.rs:693.
- **Impact**: A documented default no form uses; a reader looking for the setup form's default finds a constant that changes nothing.
- **Refactor direction**: Delete the constant (or use it in the two messages that repeat the literal).
- **Severity & priority**: Low · priority 10 · confidence 0.9
- **Status**: deferred: sec-session-isolation (mimic/**, config/daemon.rs)

## Needs a human

- `r2-complex-orch-6` — crates/overlord/src/swarm/set_model.rs:782 (async fn relaunch, 9 params, ~49 lines); :471 (stop_and_relaunch, 7 params); crates/overlord/src/swarm/sessions_life.rs:224 (launch_main, 8 params): Too many parameters (9) with lint suppressed. set_model.rs:781-782 `relaunch` has 9 params under a bare allow, with key, name, pane, model and session all &str, so a swapped argument would compile. The cross-function claim does not hold: `stop_and_relaunch` (set_model.rs:471) takes `run: &Running` rather than separate name/pane/session/model args, and `launch_main` (sessions_life.rs:224) takes cwd, main_session, model, label, name and restore, so no shared Relaunch struct fits all three. Only relaunch's swap hazard remains, which is low.
- `r2-complex-rustlib-12` — crates/overlord-core/src/guard/rules/dispatch.rs: fn builtin (l.410), fn shell (l.1018); guard/rules/gh.rs: fn api (l.331); guard/rules/expand.rs: fn param_value (l.105); guard/rules/git.rs: fn key_runs_command (l.121): Sibling shell/graphql/expansion parsers over the CC threshold. This finding groups five functions, and the evidence holds for only some of them. key_runs_command (git.rs:121-165) is not a 'chain of string comparisons': it is a flat `match section` lookup table, and its decision count comes from the table entries, which a const list would not make simpler. param_value (expand.rs:105-166) is a one-level match on ParamOp, a faithful encoding of the bash operators. builtin (dispatch.rs:410-476) is a dispatch match, though moving the inline unalias/unset/find arms out into functions would help a little. shell (dispatch.rs:1018+) and gh::api (gh.rs:331-406) are genuinely branchy, but much of that complexity is essential to argv parsing and is documented next to the code.
- `r2-complex-web-13` — web/src/features/plugins/SandboxFrame.tsx: SandboxFrame (lines 40-167): Plugin sandbox component with 18 props. SandboxFrame (SandboxFrame.tsx:40) takes 17 props, not 18. The doc comment above it (lines 31-39) spells out the sandbox, messaging and ready-timer contract it shares between artifacts and plugin screens. The props are individually documented callbacks and options, so grouping them into objects would be cosmetic, and the gain is doubtful.
- `r2-react-arch-2` — web/src/routes/_authed/setup.tsx:5-7 (Route); web/src/features/setup/ConfigureStep.tsx:65: Rule 18: the setup route has no loader while its form reads the snapshot on mount. setup.tsx:5-7 does have no loader, and ConfigureStep.tsx:65 does read snapshotQuery. However, the shell already polls that snapshot (__root.tsx:27-31 says 'the snapshot the shell polls', and _authed.tsx draws setup inside the shell), so a loader prefetch would almost always hit a warm cache. What remains is a convention inconsistency with no observable effect.
- `r2-react-core-5` — web/vite.config.ts:59 (compiler on); web/src/features/chat/navigator/Navigator.tsx (7), web/src/features/dock/DockProvider.tsx (6), web/src/features/chat/useStickToBottom.ts (4), web/src/features/chat/Transcript.tsx (4), web/src/features/chat/SessionChat.tsx (3), web/src/features/artifacts/ArtifactPanel.tsx (3), web/src/components/Markdown.tsx (3): RC-18 manual memoisation left with React Compiler on (round-1 react-core-2, partly fixed). The React Compiler is on (web/vite.config.ts:59) and useMemo/useCallback/memo are used across about 42 files. However, the finding's leading example, Navigator.tsx:183-225, holds memos that are deliberate and commented: `marks` is keyed on the `marksDrawn` string with a biome-ignore explaining that tokens make new arrays, and `rows` is a string that feeds useLogLayout. Several DockProvider and useStickToBottom callbacks likely feed context or effect identities. The count of redundant wrappers is therefore not established.
- `r2-state-web-4` — web/src/pwa.ts:87-89 (`registration`, `deferring`), answerNewBuild pwa.ts:137-176: Mutable globals: module-level reload state drops newer builds and retries with stale captured values. pwa.ts:137-170: while `deferring` is true a newer 'overlord-sw-activated' message is dropped, and the retry reuses `byHand` and `servedBuild` from the first message. However, `window.location.reload()` loads whatever the active worker now serves, so the page still lands on the newest build. Only RELOADED_FOR records an older id and `byHand` may be stale, so the consequence is marginal and unproven.
- `r2-design-web-1` (follow-up): `useCopy` (lib/copy.ts) and the follow-ups copy in inbox/followups.tsx call `navigator.clipboard.writeText` without the secure-context guard Note.tsx and PromptPieces.tsx have; on a non-secure origin they throw instead of showing their failure notice. A bug fix for its own ticket.
- `r2-state-orch-1`: hung.rs keeps an episode per session for the daemon's life; pruning it would change what a returning (re-added) session gets: a decision, not a refactor.

## Considered but not flagged

- `r2-arch-rustlib-3` — crates/overlord-core/src/guard/mod.rs: trait Probe (24 methods, l.~214-300): God trait: guard Probe mixes host git facts, overlord merge-slot facts, push-ladder authorisation and writes, vault scanning and MCP tool mapping. Refuted: `Probe` (overlord-core/src/guard/mod.rs:209-293) is documented as 'Every fact about the host the checker reads'. It is the pure interpreter's single, deliberate host port, with two production implementors (guard/host.rs:382, guard/node_exec.rs:123). The finding's claim that node_exec silently refuses ladder lookups is wrong: it overrides `protected_push`, `record_protected_push` and `renumber_push` (node_exec.rs:181-209). Only `vault_scan`, `program_path` and `file_kind` fall back to defaults. Splitting the port into five traits adds plumbing for little leverage. The real defect here, a write behind the facts port, is already covered by r2-arch-rustlib-1.
- `r2-arch-web-8` — web/src/pwa.ts:15,132,190; web/src/features/shell/Footer.tsx:45,91; web/src/features/chat/drafts.ts:5: App-level module reaches into a feature for a singleton store (asymmetric draft ownership). Refuted: The central claim does not hold. pwa.ts is not the only root file importing a feature: main.tsx:15-18 imports features/chat/drafts, notify, reading and theme, and the routes import features throughout. App-level files composing features is the normal direction here, not an inversion. The asymmetry is also deliberate. Ask drafts are a pure in-memory module singleton (packages/core/src/asks/drafts.ts:10), while composerDrafts needs the web-only browserStore from @/lib/storage (features/chat/drafts.ts:1-5), so it has to be built in web. The chat<->shell cycle does exist (Footer.tsx:45 imports chat/drafts; chat/SessionChat.tsx:18 imports shell/PageHeader), but moving it to lib is minor friction at most.
- `r2-clarity-web-6` — web/src/routes/_authed/processes.tsx:31 (useNowEvery(1000)): Magic number where a named step exists. Refuted: The finding says nothing explains the 1000. But the doc comment just above, processes.tsx:24, says the clock is "in seconds for the running ages", so the one-second tick is documented as deliberate. What remains is a single inline literal, which is trivia.
- `r2-complex-daemon-12` — crates/overlord/src/daemon/compose.rs:233-394 parts: Wiring function, low branching but 160 lines. Refuted: parts in daemon/compose.rs:233-394 is flat wiring, and its #[allow] reason at line 230 states a deliberate design: later layers append `parts.…` lines between the two statements. That is a documented extension point, and with CC around 2 it adds no real complexity.
- `r2-complex-daemon-3` — crates/overlord/src/supervisor/stagnation.rs:755-864 check; 720 notify_main: Long function, many early exits, 8 params helper. Refuted: supervisor/stagnation.rs:717-720 `notify_main` carries an explicit `#[allow(clippy::too_many_arguments, reason = ...)]` that documents the 8-parameter choice, which is a deliberate-design counter-signal. `check` (755-864) already delegates assessment to `assess`, `read_run`, `detail` and `body`, and what remains is one coherent per-row gather→assess→record loop. Most of its branch count comes from `?` and `continue`.
- `r2-complex-daemon-5` — crates/overlord/src/secrets/self_service.rs:367-458 apply (also 275 record, 116 authorize): Long function, 5-deep nesting inside a transaction closure. Refuted: secrets/self_service.rs:365-366 documents why the closure returns `Result<Result<Applied,String>,Error>`: a refusal must commit its audit row and nothing else, so `db.tx` has to return Ok on a refusal. The nested Result is therefore required by the design. `record` (line 275) already groups its arguments as `target` and `outcome` tuples. store.rs:279-282 `write_on` carries a documented `#[allow(clippy::too_many_arguments, reason=...)]`. `apply` runs about 14 branches, which is under the CC>15 threshold.
- `r2-complex-daemon-8` — crates/overlord/src/mcp_auth/omp_mcp.rs:378-473 start_login: Long function spanning transport, protocol and timing. Refuted: start_login runs from omp_mcp.rs:378 to 473 and is long. The claim that the frame protocol cannot be tested on its own does not hold: frame parsing is already the pure function login_frame (omp_mcp.rs:325), unit-tested at lines 567-596, and the LoginRunner trait (line 370) is the seam for tests. What is left in the loop is a thin read-and-dispatch wrapper, and there are 7 map_err sites, not 9.
- `r2-complex-orch-13` — crates/overlord/src/swarm/waiting_on.rs:277-365 (fn one): Long linear priority chain with 6 parameters. Refuted: In swarm/waiting_on.rs:277-365, `one` is a flat ordered precedence chain with each early return documented as following WaitingKind's order. Most branches already delegate to named helpers (session_gone, queued_fact, wait_fact, slot_red_fact, merge_fact), and the finding itself admits the intent is clear. Moving four inline literals or bundling parameters is cosmetic and not a demonstrated defect.
- `r2-complex-orch-4` — crates/overlord/src/rpc/agent_commands.rs:159-290 (fn parse): Large tag-to-variant parse with repeated field extraction. Refuted: rpc/agent_commands.rs:159-290 already uses shared accessors (`strict`, `required_string`, `optional_string` with EmptyString, `images_of`). Most arms are 2-6 lines. Only the limit, rank, summarize and queue arms extract a field inline, each with a different, type-specific error message, so the claimed copy-pasted per-field extraction does not hold. A flat tag-to-variant match is the natural shape for this parse.
- `r2-complex-rustlib-6` — crates/overlord-db/src/history.rs: fn create_and_backfill (l.83-236): Migration-style backfill in one 150-line function with repeated SQL-row boilerplate. Refuted: create_and_backfill (overlord-db/src/history.rs:83) is shipped migration Step 54, registered at migrations.rs:553. Shipped migration code is frozen, which is an explicit counter-signal, and the step is never extended with new source tables.
- `r2-complex-web-4` — web/src/features/artifacts/ArtifactPanel.tsx: ArtifactPanel (lines 63-296): Long component with many hooks, props and inline closures. Refuted: The concerns the finding says are tangled are already extracted from ArtifactPanel.tsx:63-296. The frame lifecycle lives in useArtifactFrame, the cite flow in useCiting, resize in useFrameResize, and reveal in useReveal. onMessage (~108-115) is a 2-branch dispatch, not a protocol switch. What remains is composition plus a 3-way note computation (134-170) and the render of the failure, opening and frame states, so the estimated CC 46 and 'frame protocol tangled' are overstated.
- `r2-complex-web-7` — web/src/features/chat/EventLine.tsx: EventLine (lines 51-205): Component with ~17 props that is mostly flag-driven layout. Refuted: EventLine (web/src/features/chat/EventLine.tsx:51-205) is a reusable row primitive with 5 consumers (Group, IrcLine, Message, Thinking, ToolCall) and its own test file. Every one of its 16 optional props has a doc comment, and the find-in-page effects (78-95) are about 18 short lines. Folding findable, detailInBody and wraps into one variant would change its public contract, not just refactor it. The remaining friction is trivial.
- `r2-dead-daemon-1` — crates/overlord/src/date_parse.rs cursor_of (l.38), utc_day (l.45), utc_iso (l.55): Unreferenced exports (test-only helpers in a production module). Refuted: cursor_of (date_parse.rs:37-38), utc_day (:44-45) and utc_iso (:54-55) are all gated `#[cfg(test)]`. They are test helpers that never compile into the shipped daemon, not dead production exports. Their only callers are in src/tests/{date_parse,ci_main_pass,api_events}.rs.
- `r2-dead-daemon-9` — crates/overlord/src/secrets/mod.rs require_secret (l.155): Unreferenced export. Refuted: `require_secret` at secrets/mod.rs:154-158 is already gated with `#[cfg(test)]` (line 154), so it does not exist in production builds. This matches the counter-signal for test-only items that are already gated, and round 1 fixed it.
- `r2-react-arch-4` — web/src/features/chat/navigator/Navigator.tsx:199-200: Rule 24: useMemo keyed on a token instead of its real input, suppressed lint. Refuted: Navigator.tsx:194-200 is a deliberate, commented design: marksDrawn is derived in the same component from each mark's kind and key, and the biome-ignore states why. NavMark (packages/core/src/chat/navigator/entries.ts:32) adds only `section`, which Minimap/looks never read (grep finds no `.section` use on marks). The claimed stale-value risk therefore has no observable path, and the invariant does not live in another module.
- `r2-react-tooling-1` — web/src/features/chat/useGrowingBox.ts:14-19 (useGrowingBox); web/src/features/chat/useSuggestionAnchor.ts:21-36 (useSu…: Rule 20: exhaustive-deps silenced as a pattern for 'trigger' dependencies (a value listed in deps that the effect body never reads). Refuted: The count is wrong. web/src has 18 `useExhaustiveDependencies` suppressions, 17 without Navigator.stories.tsx, not 21. About 11 do follow the trigger shape (useGrowingBox.ts:14, useClamped.ts:13, useCountdown.ts:40/44, measureLog.ts:54, DockTabs.tsx:48, Minimap.tsx:245, Navigator.tsx:199, Transcript.tsx:322, Shell.tsx:41, useSuggestionAnchor.ts:21). But each one sits on a single effect with a specific comment saying why the value is a deliberate trigger, which is the counter-signal for a documented design choice. The proposed `useLayoutMeasure` would only move the suppression, because the triggers still go in an array the body never reads. It is a known React idiom, not duplicated logic.
- `r2-react-tooling-2` — web/src/features/chat/Composer.tsx:247-256 (cited restore effect); web/src/features/chat/useChipEditor.ts:166-172 (care…: Rule 20: mount-only effects read props/state with deps suppressed instead of initialising state. Refuted: The Composer fix can't be done. `cited` and `setCited` are props the page owns (Composer.tsx:86-87, 127; 'the page owns them (useComposer)'), so there is no `useState` in Composer to fold the citations into. `kept` is a constant from `useState(() => composerDrafts.load(...))` (Composer.tsx:141), so it can never become reactive. useChipEditor.ts:167 is the same once-on-mount layout effect with a documented reason. Both suppressions are correct as written.
- `r2-state-daemon-2` — crates/overlord/src/memory/local_model.rs :: static EMBEDDER, static RERANKER (lines 177-178), Lazy::with (lines 138-17…: Process-wide convenience cache keyed on nothing while its loader depends on the caller's Env. Refuted: Keeping one model for the whole process is a documented choice. The module doc says models are 'loaded on first use and kept for the process' and that failed loads are remembered for RETRY_AFTER (local_model.rs:1-13). `runtime` says 'one environment per process… A failure is the same on every call' (local_model.rs:98-99). In production a process has one Env, so `model_dir(env)` = overlord_root/models never varies between calls. Under test, `availability` refuses on OVERLORD_UNDER_TEST (local_model.rs:79-81), so tests never load a model. No concrete path mixes Envs.
- `r2-state-orch-2` — crates/overlord/src/swarm/names.rs :: pick_name (l.152-180): Hidden side effect: a selection-named function that writes. Refuted: The reservation is documented next to the code: the pick_name doc says 'reserved in the same transaction' (names.rs:150-155), and spawn.rs:211 says 'Pick and reserve a fresh name'. The finding is also inaccurate: there are two production callers (sessions_life.rs:309 and spawn.rs:218), not one. A rename would also touch the doc reference in swarm/mod.rs:87, which is off-limits (github-app-overlordd).
- `r2-state-web-5` — web/src/features/theme/colourTheme.ts:96-108 (applyColourTheme), called from startColourTheme:121-130: Hidden side effect: drawing function persists to localStorage. Refuted: applyColourTheme (colourTheme.ts:96-108) does write APPLIED_THEME_KEY, but its doc comment at line 95 states it: '...and keep what `theme.js` draws before first paint', and the module header (lines 1-5) explains the cache. That is a documented, deliberate design choice stated next to the code.
- `r2-state-web-6` — web/src/features/auth/Gate.tsx:36 (`let handoff`), Gate useLayoutEffect 62-76: Mutable global flag coordinating component instances. Refuted: Gate.tsx:32-36 documents the `handoff` flag as a deliberate same-commit focus hand-off between card swaps. The cleanup at lines 68-75 resets it with queueMicrotask, so it does not survive past the commit, which contradicts the claimed leak across tests and renders.
