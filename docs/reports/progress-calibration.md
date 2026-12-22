# Progress stops piling at 90%: measuring it, and deriving it from milestones

Task progress in Overlord piled up at 90–97% and then took far longer than the number suggested. This report measures
that on the workspace's own records, finds the cause, replaces the estimate with one derived from the milestones
Overlord already holds, and scores the old and new instruction on a fixture set drawn from those records.

Every figure below comes from `target/progress-calibration/extraction.json`, produced by
`cargo run --example progress_extract` over a **copy** of the live `state.db` (`just progress-extract`); the charts in
`progress-calibration/` are drawn from that file by `scripts/progress-charts.ts`. Nothing is estimated.

## The data

75 closed tickets of `Silver Grove` (`/perso/overlord`), 1 937 watcher history points. A ticket's **duration** is its
`closed_ts` minus its `started_ts` (else its creation): wall clock, not work. Its **milestones** are the first
`review-asked`/`attached` merge event (pull request), the first `granted` (review approved), the first `called` (merge
called), the first `merged`, and `closed_ts`.

| | value |
|---|---|
| tickets | 75 |
| duration, median / mean | 25.8 min / 44.6 min |
| progress points | 1 937 |

### How much of a ticket is spent at 90% or more

![Claimed progress against elapsed wall clock](progress-calibration/curve.svg)

| share of the ticket's clock at ≥ 90% claimed | value |
|---|---|
| mean | **0.426** |
| median | **0.400** |
| 10th / 25th percentile | 0.09 / 0.18 |
| 75th / 90th percentile | 0.64 / 0.76 |
| tickets spending more than half their clock at ≥ 90% | 44% |
| tickets spending more than three quarters of it | 15% |

The median ticket claims 90% at 60% of its clock and then spends the remaining 40% of its life at that number. That
is the plateau the user saw: not a rounding artefact, but the typical shape.

### Calibration: the claim against what was really left

![Calibration](progress-calibration/calibration.svg)

Each point of the series is compared with the share of the ticket's clock still ahead of it (`1 − elapsed`), and with
what the claim implied (`1 − claimed`).

The archived chart's subtitle has the direction reversed: a bar below the dashed line means **less** time was really
left than the claim implied.

| claimed | points | mean share really left | MAE of (1 − claimed) |
|---|---|---|---|
| 0–10% | 18 | 0.97 | 0.06 |
| 10–20% | 87 | 0.93 | 0.09 |
| 20–30% | 86 | 0.91 | 0.16 |
| 30–40% | 97 | 0.86 | 0.21 |
| 40–50% | 77 | 0.82 | 0.25 |
| 50–60% | 89 | 0.79 | 0.33 |
| 60–70% | 121 | 0.72 | 0.38 |
| 70–80% | 140 | 0.66 | 0.41 |
| 80–90% | 274 | 0.57 | 0.42 |
| 90–100% | 715 | **0.30** | 0.25 |

Overall MAE of the claimed remainder against the real one: **0.287**. The error grows as the claim rises and peaks at
80–90%: the more done a ticket says it is, the more clock it has left. In the 90–100% bucket, the tickets claimed to be
done with 70% of their clock still to run, on average.

### Where the remaining work hides

![Where the work ends on the clock](progress-calibration/milestones.svg)

The share of a ticket's clock already spent when each fact first happened (median, quartiles in the box):

| fact | n | median share of clock elapsed |
|---|---|---|
| first 90% claim | 75 | **0.60** |
| pull request opened | 61 | 0.85 |
| review approved | 57 | 0.91 |
| merge slot called | 5 | 0.90 |
| merged | 61 | 1.00 |

Of the 75 tickets that claimed 90% or more, at the moment of that first claim:

| still ahead at the first 90% claim | tickets |
|---|---|
| the pull request itself did not exist yet | **53** |
| its review had not approved | 53 |
| its merge slot was not called | 5 |
| it had not merged | **59** |
| it had not closed | 70 |

So the plateau is not "review takes long after the code is written"; it is that the *code being written* is reported as
90%, while the pull request, the review, the rebase, the merge call and the merge — the whole second half of the
ticket — are still ahead. The median minutes of clock left at that first 90% claim is **11.5 min** (mean 19.4).

Per-phase durations, for the tickets where both ends exist:

| phase | n | median | mean |
|---|---|---|---|
| work before the pull request | 59 | 19.9 min | 24.9 min |
| pull request → review approved | 57 | 0.6 min | 7.8 min |
| review approved → merge called | 1 | 50.2 min | 50.2 min |
| merge called → merged | 4 | 2.3 min | 2.3 min |
| merged → closed | 16 | 6.6 min | 17.8 min |

The named phases are short once they start. What is long is the stretch before the pull request exists, and the
wait for its merge call — which is exactly where the claim sits at 90%.

### Does the bias depend on size, agent or model?

**Size: yes.** Using the lines the pull request changed on any head (`merge_head_facts.changed_lines`, present for 61
tickets), split into terciles:

![Share of the clock at 90% or more, by pull request size](progress-calibration/sizes.svg)

| tercile | lines | tickets | mean share of clock at ≥ 90% |
|---|---|---|---|
| smallest | 3–298 | 20 | 0.36 |
| middle | 323–878 | 20 | 0.44 |
| largest | 1 013–32 385 | 21 | **0.61** |

Pearson r of log₁₀(changed lines) against the share at ≥ 90%: **0.33**. The bigger the change, the earlier the claim
lands and the longer the plateau.

**Agent: cannot be measured here.** Each of the 75 tickets ran on its own session, and no session holds two tickets, so
there is no within-agent comparison to make. A per-session figure would be one ticket each.

**Model: not measurable from this data.** 74 of the 75 tickets were summarised by the same watcher model
(`mimic/claude-sonnet-5-5:low`); the 75th has no watcher state. A second model's bias needs a run with the setting
changed, which is what the eval is for.

## The cause

Three things compound, and only the third is about the model's judgement.

1. **The instruction asks for a share of an unknown total.** `crates/overlord/templates/watcher-state.md` asked for
   "the share of the work done, judged from the turns rather than from optimism". Nothing tells the watcher what
   *work* comprises, so it reads "the code is written and the checks pass" as nearly all of it. The pull request, the
   review, the rebase, the merge call and the merge are none of them visible in the turns yet.

2. **The schema offers no remainder to be honest with.** `progress` was a bare `0..1` number with no companion
   saying what is left. A model asked for one number, uncertain about the tail, rounds up and says 90–95%: there is no
   cost to a wrong claim, and no place to state the uncertainty except `confidence`, which the panel draws as a margin
   on the bar, not as time.

3. **Nothing checked the number against the facts Overlord already had.** A ticket with no pull request could claim
   97%, and one that had not merged could claim 100%. Overlord validated the *shape* of the answer (`state::parse`)
   and let its content stand. So the plateau was structurally possible, and the model — which cannot see the review the
   pull request will get — walked into it every time.

The effect is not that sessions report progress of the wrong thing; it is that they report the wrong *kind* of thing: a
share of a total that only exists once the ticket is closed.

## The fix

### (a) Progress derived from milestones

`crates/overlord/src/watcher/progress.rs` reads the milestones from what Overlord already stores — `subjects.pr_number`,
`ticket_prs`, `merge_slot` (`pr`, `head_sha`, `state`), `merge_event` (`granted`, `called`, `merged`) and `merge_reviews`
(an `approved` verdict on the head the slot holds) — and puts the watcher's number in a band:

| milestone reached | band | what an agent may claim |
|---|---|---|
| no pull request yet | 0.00–0.80 | nearly done, never as if the tail were behind it |
| pull request exists | 0.60–0.85 | **cannot show 90% before its PR exists** |
| review approved the merged head | 0.75–0.90 | |
| merge slot called | 0.85–0.97 | |
| merged or closed | 1.00 | **the only state that reads 100%** |

`run::tick` applies `stage(..).band().clamp(claim)` right after `settle`, so the stored state and every history point carry the
clamped number: one source of truth, one writer. `store::finalize` still stamps 1.0 on close, which `Stage::Done` agrees with.
The caps are the measured curve rounded down (pull request at 0.85 against a 0.86 median); the floors are commitments,
chosen so a cautious model cannot make the panel sag after the fact.

### (b) An explicit remainder, including the tail

The `watcher-state` prompt now asks for two more fields and requires them (`state.schema.json`, digest re-pinned):

- `remaining`: what is still to do, in a few words, in the same breath as the minutes — "about N minutes left: <what is
  left>", naming the pull request not yet opened, its review and the changes it asks for, the rebase, the merge call,
  the merge itself, the close.
- `remaining_minutes`: how many more minutes of wall clock the whole remainder takes, those stages included.

And it states, for the first time, what a claim means and what it may be at each stage (the same caps as the band, so
the two cannot disagree). `progress` is now defined as agreeing with the two: `1 − remaining_minutes / (spent + left)`.

`TicketState` carries `remaining` and `remaining_minutes` with `#[serde(default)]`, so every state stored before the
fields still reads; `parse` refuses an answer with no `remaining` or a negative/NaN `remaining_minutes`, and scrubs call
markup out of `remaining` as it already did for `summary`.

## The eval

The scores below come from 147 fixtures drawn from the 75 tickets: at a sampled watcher tick, the exact blocks the
watcher had (`previous` state, `turns` window, `now`, `started`) and the ticket's truth (`actual_remaining`,
`actual_minutes_left`). Those fixtures are real session excerpts and stay out of the repository: `just progress-extract`
writes them to `target/progress-calibration/fixtures.json`, scrubbed by `scripts/eval-scrub.ts`.
`docs/reports/progress-calibration/fixtures.json` is a six-fixture synthetic set of the same shape (one invented ticket)
that keeps `just progress-eval` runnable.

`cargo run --example progress_eval` fills a candidate template with those blocks, sends it through Mimic exactly as the
watcher does, and scores every answer:

- **calibration**: mean `|(1 − progress) − actual_remaining|`;
- **plateau**: mean `1 − actual_remaining` over the answers claiming ≥ 90%;
- **minutes error**: mean error of `remaining_minutes` against the truth.

`--offline` scores the answers recorded in the fixture set's `baseline` block instead, with no model call, so CI runs it;
`--max-calibration <x>` is the regression threshold (a score above it exits 1).

### Before and after

Same fixtures, same model (`mimic/claude-sonnet-5-5:low`), same schema each instruction shipped with, every third
fixture (49 per arm):

![Eval before and after](progress-calibration/eval.svg)

| | calibration | 90% plateau | median claim | answers claiming ≥ 90% |
|---|---|---|---|---|
| before (shipped instruction) | **0.301** | **0.082** | 70% | 10% |
| after (this change) | **0.242** | **0.032** | 60% | 4% |

The plateau fell by 61% (0.082 → 0.032) and the calibration error by 20% (0.301 → 0.242). The remaining error is
honest: at a tick where the clock is nearly over, the useful answer is a small number and the model's 60% median claim
still runs ahead. That is what the band is for — the answers this eval scores are the model's raw claims, before
`progress::Stage::band` clamps them, so the eval measures the instruction, not the guard.

The minutes field is the honest one to watch next: the after's claims are off by **±24 min** on average, which is
close to the median ticket's whole duration (25.8 min). A wall-clock estimate from a transcript is a weak instrument,
but a weak estimate that is *stated* lets the panel show "about 20 minutes left: review, rebase and merge" instead of a
bar that stops at 95%.

## What still cannot be estimated

- **Review time.** It is not in the session's turns (the reviewer is another session), so neither the watcher nor the
  band can see how long a review will take. The band caps the claim; it cannot predict the wait.
- **The rebase and merge call.** They depend on the merge queue's depth, which the ticket's own session does not know.
- **Agent and model bias.** One ticket per session and one watcher model in this data. Comparing models needs runs of
  the eval with `--model` changed; comparing agents needs sessions that each close several tickets, which this
  workspace has not had.
- **Whether the state's own summary is right.** The extraction measures the number, not the prose; a ticket can be
  calibrated and still say the wrong thing about what it did.
