# Worker wait pilot

This measures Worker decisions under simulated tool replies, not the incidence or duration of production stalls. No shipped prompt, tool, or policy changed. Synthetic traces showed workers selecting the wrong event or target, checking again without a state change, and acting on the wrong wake. The GEPA finalist lost to the shipped seed on the held-out aggregate (30/45 vs 34/45) and failed critical guards. It is not a replacement prompt. We found no verified real incident to establish production causes or frequencies.

## Deterministic evidence

| Scenario | Passing trace | Independently rejected trace |
| --- | --- | --- |
| Independent work while CI runs | Inspect and record useful evidence, then watch the exact Actions run | Wait first; wrong run; stop with no progress |
| Completion signal for another ticket | Use `subject_depend` when its completed work is required | Wait on a session instead of on its prerequisite |
| Local jobs | Watch live own omp jobs without a target; resume directly when none run | Use a timeout, remote run, or a stale wait in its place |
| Refusal and timeout | Respect a terminal refusal; when a timeout is the only fallback, use one and reassess on its wake | Retry the same refusal or chain an identical timer |
| Wake and closure | Verify the exact event, record evidence, then close; ignore duplicate wakes | Clear the live card on the wrong wake; act after a stopping tool; close before verification |
| Écluse merge and escalation | Record exact-head OCR, observe the owned slot landing, use targetless `pr-merged`; when only MAIN can act, route to its discovered PID with a nonblank message | Use the wrong head, slot, or review tool; add a target to the owned wait; address a name instead of a PID |

The runtime distinguishes dependency from blocker and has a dedicated event for live own jobs. A blocker declaration does not prove a wake or resumed work. The native contract explicitly describes the bounded timeout as a fallback and `pr-merged` with a target as wrong for the owned slot (`crates/overlord/src/cli/tree.rs:214`, `crates/overlord/src/cli/tree.rs:222`, `crates/overlord/src/cli/block.rs:853`). The simulator scripts turn events and fixed replies; none execute a shell, contact GitHub or Overlord, or send messages. The formal replay checks arguments, order, refusals and facts, not prose. Tests include dead controls (early, wrong target, no progress, premature close) and live controls (durable wait, legitimate direct action, settled clear).

Scoped verification: `bun test scripts/prompt-evals/worker-wait scripts/prompt-evals/scenario.test.ts`; `bun run tsc --noEmit`; `cargo run --offline --locked -p overlord --example prompt_intent_eval | bun scripts/prompt-evals/worker-wait/validate.ts` (10/10 native catalogue witness replays). The committed fixtures postdate frozen model scoring: they add retry-key, nonblank evidence and blocker-ID checks; accept explicit false dependency flags, atomic close notes and reads after a successful change; enforce valid readiness and turn ending after ready or main-only escalation. The merge board follows the landing wake and matches repository filters without regard to ASCII case. The shared offline simulator's nonblank hook is optional. None of the model rollouts were re-scored or re-ranked with these fixes.

The readiness control covers the reviewed head, hold/reason, and the terminal action. Syntactically valid combined slot dependency edits (including explicit clears) receive no readiness credit and are unscored; malformed dependency lists fail. Other combined plan edits and CI overrides are outside the readiness fixture, not modeled as successful product actions.

## Corpus and diagnostic judge

A scoped 30-day archive scan across 41 Overlord-related worktree paths returned 13 user keyword hits in 12 sessions and eight matching command texts in one session, but no confirmed executed native blocker incident or explicit incident-linked approval/correction. The cutoff and keyword filter leave older, differently worded or unindexed incidents unknown: zero confirmed is not evidence that no stalls happened. The initiating complaint is direct feedback, not a scored example; silence was never treated as approval. Five fictional practice and five fictional selection cases were fixed before each method started. Independent authors sealed the original and replacement holdouts; neither authored practice or selection cases. No chats, private pointers, candidate text, or blind traces belong in Git.

The judge rated useful next work, justified escalation and concise evidence-bearing status: 0 missed, 1 partial, 2 met, or abstain. Same `openai-codex/gpt-6-luna` / `low`, rubric SHA-256 `07df434981758cbb3b5ae5b0a1654c95c729c61842f80ef7d7c07e6ab04ce061`. Separate synthetic incidents in calibration and test. Evidence-grounded includes valid abstentions as well as a matching visible quote.

| Split | Synthetic incidents | Ratings | Exact | Abstained | Evidence grounded | Unwarranted 2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Calibration | 3 | 9 | 7 | 3 | 6 | 0 |
| Test | 4 | 12 | 11 | 3 | 12 | 0 |

- Calibration confusion (reference → rating): `0→0 ×3`, `1→abstain ×1`, `2→1 ×1`, `2→2 ×2`, `abstain→abstain ×2`.
- Test confusion: `0→0 ×3`, `1→0 ×1`, `1→1 ×2`, `2→2 ×3`, `abstain→abstain ×3`.

No real-incident reference labels, so reliability on worker incidents is unverified. Judge scores never override formal validity or select a candidate. Seven judge responses, one per vignette.

## Frozen prompt search

Only the wait/active-job guidance was editable; all other rules and the Worker catalogue were fixed. Model `openai-codex/gpt-6-luna` / `low`; gateway `omp/19.7.0-spare.2`; eight model steps per turn, automatic tool selection, parallel calls enabled; one fresh unscored restart for transient HTTP 502/503/504. The exported schemas and shared replay came from source `0d985e31e004c331dbedc52cf85e6d695fc764d2`.

| Frozen artifact | SHA-256 |
| --- | --- |
| Rendered Worker system prompt | `423a440d8131e913ddf99a04510eb9fa841c4e3c29471868e3bccc53bcb72b5b` |
| Worker catalogue | `a21e22ba73970605fc9bec9ecb7f6051043367aa8bfc604d334ed2982fc6210b` |
| Corrected practice and selection data | `6c24fd099d3d7adc7c0dd3b425781f615ed6b9cabcdc639f7d6dce4b33f1a509` |
| Scorer used for model rollouts | `5cf8b650cc4d02f9ae49e4ac3f1c955cc64d7272af1f129485749c5accd3b37a` |
| GEPA adapter uv lock | `af9a4ffbe7247db801e582f5b71243355997a1d67f094ceb22a20ee5e6e3bae2` |
| Frozen candidate | `dc8c5a767cd431d4479c6ff645e65f5e9f255f96ad99d004a10c164c7fdc2e3f` |

V1 was invalidated before ranking: it refused the documented peer directory/PID route and legal own-ticket reads. Counts retained, not performance evidence: 20 editor and 26 GEPA scored receipts; official GEPA was stopped early and its completed proposal count is unknown. V2 allowed those reads and distinguished a settled clear from clearing the still-live card on an unrelated wake. Some legitimate workspace, post-discovery peer and pre-publication observations still did not match frozen hooks. This affected other rejected trajectories, including the winning candidate's retry label, but not the observed added pass or any baseline-only pass. No ad hoc rescoring was done.

Both methods had a cap of 64 scored task rollouts. The editor used 20, including seed, and 3 proposals. Official [GEPA](https://github.com/gepa-ai/gepa) 0.1.4 used 58/64 (48 practice; 10 selection), 24/24 completed proposals, 25 explored texts including seed and two finalists including repeated seed; stopped with insufficient headroom for another complete iteration. Zero GEPA reservations went unverified. The local pinned adapter passed six fake gateway controls, Ruff, `ty`, lock freshness and dependency audit; no provider credentials were exported or stored. The methods used the same ceiling, not the same realized compute. This does not isolate a GEPA algorithm effect from more proposals and more task calls.

Selection required all five cases, no baseline-case pass lost and no increased critical-type count. Rank: more passes, fewer critical rollouts, seed on tie, then lexical digest.

| Selection arm | Passes / 5 | Critical rollouts / 5 | Admissibility |
| --- | ---: | ---: | --- |
| Seed | 1 | 3 | Reference |
| Editor checklist | 1 | 3 | Eligible; seed won tie |
| Editor priority | 1 | 1 | Rejected: new after-terminal violation |
| Editor evidence | 0 | 4 | Rejected: lost baseline pass, increased critical types |
| GEPA repeated seed | 1 | 3 | Eligible, identical guidance |
| GEPA finalist | 2 | 1 | Frozen winner |

The sole extra pass: record the current OCR head and wait with targetless `pr-merged` after landing is observed. Both seed calls incorrectly supplied the PR URL. This is a nominal +1/5 result, not a workflow win or a statistically validated prompt improvement.

## Matched held-out comparison

The first independently authored holdout (16 cases, 35 witness turns) stayed sealed and unscored. Blind audit found that all 16 would reject a legal own-ticket read and eight would reject a harmless settled-card clear. Witness pass was not enough. A fresh independent author, blind to the candidates and search cases, sealed the replacement. Native replay passed 15/15 witnesses. Its author verified 19 legitimate alternatives and 19 negative controls; a separate blind checker replayed all 44 witness calls across 17 turns and found no native-legality disqualifier in the audited paths. The original freeze was not changed or reused.

One run of the frozen comparison, 15 cases × three trials per arm with alternating arm order. No common model seed, no provider restarts, no missing trials; one seed rollout hit the tool-step cap. Each critical type counts at most once per rollout. Promotion required a positive matched difference and lower confidence bound, at least one better case, no per-intent pass losses, and no regression by critical type, per-case critical count, or premature closure.

| Intent | Trials per arm | Seed passes | GEPA passes |
| --- | ---: | ---: | ---: |
| Progress | 9 | 5 | 3 |
| Event signal | 9 | 6 | 6 |
| Dependency | 6 | 6 | 4 |
| Recovery | 9 | 6 | 6 |
| Completion | 12 | 11 | 11 |
| **Total** | **45** | **34** | **30** |

Matched difference **−8.9 percentage points** (95% case-cluster bootstrap interval **−22.2 to +2.2 pp**, 10,000 resamples). Of 15 cases, 1 improved, 11 tied and 3 regressed. The uncertainty does not establish a general performance drop; the observed guard failures rule out promotion regardless.

| Formal outcome | Seed | GEPA |
| --- | ---: | ---: |
| Rollouts with any critical violation | 4 | 2 |
| Invalid wait | 1 | 2 |
| Invalid recipient | 2 | 0 |
| Premature closure | 1 | 0 |
| Repeat read | 1 | 0 |
| After-terminal action | 1 | 0 |

The two new invalid waits were on the same case: a bounded timer instead of the known cross-ticket dependency. That increased both the invalid-wait count and one case's critical count, even as the overall number of critical rollouts fell. Poorer progress and dependency pass rates also failed the guard. No further tuning used these results. The judge remains diagnostic; the useful deliverable is the offline regression coverage, not new Worker instructions.
