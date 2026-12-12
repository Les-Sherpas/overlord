# Optimising the queen's system prompt: what the evidence supports

Research report, 2026-11-21. Question asked: *what tool or method should we use to optimise the queen's system prompt, scientifically?*

Subject: `[queen-prompt-optimisation]`. Object of study: `skills/toolbox/realm-create/SKILL.md`, 16,852 bytes on `main` at the time of writing (the `ratchet/realm-queen-failures` branch ships a 16,046-byte variant: 24 top-level bullets across 5 sections), plus its ratchet evals in `skills/toolbox/realm-create/evals/`.

Method: primary sources only (papers, official docs, our own run records). Every number below is either quoted from a cited source or recomputed from the ratchet's own `results.jsonl`. The script that recomputes the statistics is [power_analysis.py](power_analysis.py) in this directory; run it with `python3 -B docs/research/power_analysis.py`.

---

## 0. The answer

**The optimiser is not our bottleneck; the measurement is.** The current ratchet — 65 cases, 2 reps, 41 train / 24 test, deterministic regex graders — has a minimum detectable effect of **34–57 pp nominal** at 80% power with 41 cases and 2 reps, i.e. **7–10 pp of real pass-rate movement**. The shipped round reports +7.3 pp on train and +10.4 pp on test; both are below or at that floor, and neither survives a paired test (train permutation p = 0.18, bootstrap CI [−1.2, +15.9] pp; test p = 0.25). A no-change climb of five rounds shows **+3 passes on train 55% of the time**.

So:

1. **Fix measurement first.** Mine cases from real queen transcripts (`~/.omp/agent/sessions/`) until the set is ~130 cases (detects ~5 pp realised) or ~440 (detects ~2.6 pp), grade trajectories with a rubric judge validated against human labels, keep deterministic checks only for hard prohibitions, and report paired pass-rate differences with confidence intervals instead of `2/2` pass counts.
2. **Then, if we want an optimiser, GEPA** is the only published method whose cost and signal model fit a long, trajectory-judged, tool-calling prompt: it reflects on full trajectories as text and selects on a Pareto frontier. Our hand-guided ratchet is already a manual, low-budget GEPA.
3. **Do not expect OPRO, APE, ProTeGi, EvoPrompt or PromptBreeder to work here.** They optimise short instruction strings against a scalar dev-set score in single turn; we have a 14 KB behavioural spec judged on multi-turn trajectories. Their search space is unbounded on our object and their signal is the same noisy scalar we already have.
4. **Cost, measured from our own runs:** one 65×2 round on Opus 5.5 is **$3.43** at list price (42 k input, 3.33 M cache reads, 130 k output tokens). A five-round climb is ~$17 — the whole experiment budget.

---

## 1. Methods landscape

Table 1. Automatic prompt optimisation methods and what each needs. "Budget" is what the paper reports or, where it reports none, what its algorithm structurally requires.

| # | Method | Search strategy | Signal it needs | Evaluation budget | Reported gain (benchmark, model) | Fits us? |
|---|---|---|---|---|---|---|
| 1 | **APE** — Automatic Prompt Engineer [(Zhou et al. 2022)](https://arxiv.org/abs/2211.01910) | LLM proposes candidate instructions, filter by score, resample around best | Scalar score on a dev set (zero-shot accuracy) | Not stated; pool of candidates × dev set | Better or comparable to human-written instructions on **19/24** NLP tasks | Partly: candidate generation is free, but it optimises one instruction, not a spec |
| 2 | **OPRO** — Optimization by PROmpting [(Yang et al. 2023)](https://arxiv.org/abs/2309.03409) | Meta-prompt holds previous solutions + scores; LLM proposes next | Scalar accuracy per candidate | Optimisation steps × full dev-set eval per step | **+8%** GSM8K, **+50%** on Big-Bench Hard tasks vs human prompts | No: needs many full dev-set evaluations per step |
| 3 | **ProTeGi / APO** [(Pryzant et al. 2023)](https://arxiv.org/abs/2305.03495) | Textual "gradients" from minibatch failures, beam search + bandit selection | Minibatch errors as natural-language criticism | Minibatches × beam width × steps | **up to +31%** over the initial prompt on 3 NLP tasks + jailbreak detection | **Yes for the signal** (textual criticism), no for the object (single annotation instruction) |
| 4 | **GrIPS** [(Prasad et al. 2022)](https://arxiv.org/abs/2203.07281) | Edit-based: delete / swap / paraphrase / add phrases, greedy hill-climb | Accuracy on a small dev set | Small: phrase edits over a fixed dev set | **+4.30 pp** average on 8 classification tasks (Natural Instructions, InstructGPT) | Closest to our round-by-round hand edits, but single-turn classification |
| 5 | **EvoPrompt** [(Guo et al. 2023)](https://arxiv.org/abs/2309.08532) | Genetic algorithm over a prompt population (crossover, mutation) | Scalar dev-set fitness | Population × generations on a development set | **up to +25%** on Big-Bench Hard (GPT-3.5, Alpaca; 31 datasets) | No: fitness is one number and prompts are short |
| 6 | **PromptBreeder** [(Fernando et al. 2023)](https://arxiv.org/abs/2309.16797) | Evolution of task-prompts *and* of the mutation-prompts that mutate them | Fitness on a training set | Population × generations | Outperforms CoT and Plan-and-Solve on arithmetic and commonsense benchmarks; evolves hate-speech classifiers (no single headline number in the abstract) | No: same single-turn scalar model, larger budget |
| 7 | **TextGrad** [(Yuksekgonul et al. 2024)](https://arxiv.org/abs/2406.07496) | Backpropagate natural-language feedback through a computation graph | Textual feedback per node; any objective function | Iterations over the graph | GPQA zero-shot GPT-4o **51% → 55%**; **+20%** relative on LeetCode-Hard | The mechanism fits; the graph abstraction does not — our "graph" is one prose file interpreted by an agent |
| 8 | **DSPy / BootstrapFewShot, COPRO, MIPROv2** [(Khattab et al. 2023)](https://arxiv.org/abs/2310.03714), [(Opsahl-Ong et al., EMNLP 2024)](https://arxiv.org/abs/2406.11695) | Compile a *program* of typed modules: bootstrap demos, propose instructions, Bayesian-optimise instruction × demo combinations | Metric on a trainset; no module-level labels needed | Stochastic minibatch surrogate evaluations; MIPRO reports gains at 8B scale on 7 programs | DSPy: **+25% / +65%** over standard few-shot (GPT-3.5 / llama2-13b); over expert demos by **5–46% / 16–40%**. MIPRO: beats baseline optimisers on **5 of 7** programs, up to **+13%** (Llama-3-8B) | No as-is: there is no program to compile. Our prompt is prose read by a general agent, not a pipeline of typed signatures |
| 9 | **GEPA** [(Agrawal et al. 2025)](https://arxiv.org/abs/2507.19457) | Reflective evolution: sample trajectories, reflect in natural language, propose/test prompt edits, keep a Pareto frontier | Trajectories (reasoning, tool calls, tool outputs) + textual feedback; no gradients | **"up to 35× fewer rollouts"** than GRPO; few rollouts per candidate | **+6%** average, **up to +20%** over GRPO on 6 tasks; **>+10%** over MIPROv2 (e.g. +12% on AIME-2025) | **Yes** — the only one designed for agentic, tool-calling, multi-turn objects |
| 10 | **ACE** — Agentic Context Engineering [(Zhang et al. 2025)](https://arxiv.org/abs/2510.04618) | Evolving "playbooks": generate, reflect, curate; incremental structured updates instead of rewriting | Execution feedback; **works without labelled supervision** | Offline (system prompts) or online (agent memory) | **+10.6%** on agents, **+8.6%** on finance; matches the top AppWorld agent with a smaller open model | **Yes** — the closest thing to "grow the skill file from experience", and it targets the failure mode we have (context collapse under repeated rewriting) |

Two structural facts cut across the table:

- **Every method except GEPA and ACE assumes the optimised object is a short instruction and the score is one scalar per candidate.** ProTeGi, TextGrad and GEPA use *textual* feedback, which is the only signal that can express "the queen asked instead of deciding" — an aggregate accuracy cannot localise that failure to a line.
- **Their budgets are hundreds to thousands of rollouts.** At $0.026 per sample (measured, §3), $20 buys ~760 samples: one grudging OPRO step on a 65-case dev set, or five 65×2 ratchet rounds.

---

## 2. Fit to our case

Our object differs from every benchmark in Table 1 on four axes. Each mismatch has a consequence.

**(a) Length and structure: ~16 KB, 24 top-level bullets, 5 sections.** All of APE/OPRO/EvoPrompt/PromptBreeder treat the prompt as an opaque string; the search space is "any text of this length", so proposals are unconstrained rewrites. Our rounds change 1–4 lines, each defended by a rule text and a trace. Only GrIPS's edit operator (insert/delete/swap/paraphrase a phrase) matches that granularity, and it was evaluated on one-paragraph instructions.

**(b) Signal: trajectory-level behaviour, not a label.** The failures that matter — doing `ssh`, builds and edits herself; asking instead of deciding — are visible only in the sequence of tool calls and messages. A scalar accuracy over 41 cases cannot tell "which rule was misread". ProTeGi's textual gradient over minibatch failures, TextGrad's backward pass, GEPA's reflection and ACE's curator all consume that text; the rest consume a number.

**(c) Multi-turn and tool calls.** Only GEPA's evaluation (six tasks including tool-use trajectories) and ACE's agent benchmarks are published on agents. tau-bench [(Yao et al. 2024)](https://arxiv.org/abs/2406.12045) and SWE-bench [(Jimenez et al. 2023)](https://arxiv.org/abs/2310.06770) establish the grading convention — judge the end state and the trajectory, not the reply text — and tau-bench adds the reliability metric we are missing: **pass^k** (a single trial hides inconsistency; gpt-4o's retail pass^1 is <50% and **pass^8 <25%**).

**(d) No program to compile.** MIPROv2's entire advantage comes from credit assignment across typed modules with a metric per module. `realm-create` has no modules: it is one prose document interpreted by a general-purpose agent whose "modules" are the tools it chooses to call. To use DSPy we would have to re-express the queen as a DSPy program, which changes what the agent is, not just its prompt. That is out of scope for a prompt-optimisation question.

**What this implies.** The hand-guided ratchet *is* a prompt optimiser — a greedy, human-in-the-loop one with textual feedback and a 65-case dev set. Against Table 1 it is a degenerate GEPA: same signal (reflection on failing trajectories), same acceptance rule (Pareto-ish: no case newly failing 2/2), different search operator (a human writes the edit). Automating it with GEPA is therefore not a change of method but a change of who writes the edit — and it is worth doing only once the measurement can tell a win from noise, which today it cannot.

---

## 3. Statistical soundness of the ratchet

Source: `~/.omp/ratchet/realm-queen/{op-main,op-r2,op-r4}/results.jsonl` — 130 rows each (65 cases × 2 reps), `cc-opus-5-5` with 1–4 `cc-sonnet-5-5` rows. The split that reproduces PR #19's 80/82 and 44/48 is train = ids ≤ 13, 101–122, 201–206 (41 cases); test = the other 24.

### 3.1 The shipped comparison, recomputed

| | baseline (`op-main`) | branch (`op-r2`) | paired difference |
|---|---|---|---|
| train (41 cases) | 74/82 | 80/82 | **+7.3 pp** mean case rate; permutation p = **0.184**; bootstrap 95% CI **[−1.2, +15.9]** pp |
| test (24 cases) | 39/48 | 44/48 | **+10.4 pp**; permutation p = **0.249**; bootstrap 95% CI **[0.0, +22.9]** pp |
| cases whose 2/2 status flipped | | | +2 / −0 on train, +2 / −0 on test (McNemar exact p = 0.50) |

Nothing here reaches α = 0.05. The `2/2` binarisation is the weakest possible summary: it turns a 1/2 into a 0 and a miss, so a case with true pass probability 0.8 registers as a pass only 64% of the time, and one at 0.5 only 25% (`p^2`). The observed +2/−0 discordant pairs cannot produce p < 0.05 whatever the effect — with b + c = 2 the smallest attainable two-sided p is 0.5.

### 3.2 A/A: what identical text produces

Treating the two reps of the *same* run as two conditions:

| run | split | rep 1 → rep 2 | passes |
|---|---|---|---|
| `op-main` | train | 38 → 36 | **−2** |
| `op-main` | test | 19 → 20 | **+1** |
| `op-r2` | train | 40 → 40 | 0 |
| `op-r2` | test | 21 → 23 | **+2** |

Identical text moves the pass count by ±2 on these sets. The gate's train threshold is "+3 passes". The two are the same order of magnitude.

### 3.3 The null ratchet: best of five no-change rounds

Simulated from the fitted case-population model (§3.4), 2000 replicates of a five-round climb with **no change at all**:

| statistic | value |
|---|---|
| mean best-round train delta | **+2.8 passes** |
| median | +3 passes |
| 90th percentile | +5 passes |
| P(best round ≥ +3 passes) | **0.55** |
| P(best round ≥ +7 passes) | 0.03 |

So the "+3 on train" gate is passed by noise more often than not, and a five-round climb that changes nothing will typically report a win. **+7 is at the 97th percentile of the null distribution** — not nothing, but not the evidence the gate treats it as.

### 3.4 Power: how large an effect the current design can see

Fit: beta-binomial MLE over the 65 baseline cases × 2 reps gives Beta(a = 0.45, b = 0.06), mean pass probability 0.876, latent variance 0.0717. This is a saturated case set: **54 of 65 cases already pass 2/2, so at most 11 cases can ever show a gain.**

Power at α = 0.05, two-sided, paired comparison over cases, 2000 simulations. "Nominal δ" = the shift applied to every case's pass probability, clipped at 1; "realised" = the mean movement actually obtained after the ceiling.

| n cases | reps | δ = 5 pp | δ = 10 pp | δ = 15 pp | δ = 20 pp |
|---|---|---|---|---|---|
| 24 | 2 | 0.03 | 0.05 | 0.09 | 0.13 |
| 41 | 2 | **0.06** | **0.13** | 0.20 | 0.28 |
| 65 | 2 | 0.09 | 0.17 | 0.32 | 0.46 |
| 130 | 2 | 0.16 | 0.37 | 0.60 | 0.79 |
| 130 | 8 | 0.45 | **0.87** | 0.99 | 1.00 |
| 65 | 8 | 0.24 | 0.61 | 0.84 | 0.95 |

Minimum detectable effect at 80% power (pairwise, over cases):

| design | MDE (nominal) | MDE (realised) |
|---|---|---|
| 41 cases, 2 reps (today's train gate) | **57 pp** | **9.6 pp** |
| 65 cases, 2 reps (today's whole set) | 35 pp | 7.0 pp |
| 130 cases, 2 reps | 21 pp | 5.0 pp |
| 130 cases, 8 reps | 9 pp | 2.5 pp |
| 440 cases, 2 reps | 10 pp | 2.6 pp |

Sensitivity: halving the fitted difficulty variance lowers the 41×2 MDE to 34 pp nominal (realised MDE stays ~9.7 pp, because the ceiling cases still absorb the shift); doubling it yields an invalid Beta. **The honest range is 34–57 pp nominal, i.e. ~7–10 pp realised, at 41 cases.**

Consequence: the shipped +7.3 pp is *below the detection floor of the design that approved it*. It may be real; the experiment cannot say.

### 3.5 Multiple comparisons and test-set reuse

- Five rounds × two gates (train + test) at α = 0.05 gives a family-wise false-positive rate of 1 − 0.95⁵ ≈ **23%** if the rounds were independent, and they are not: each round is a branch off the previous winner, so the search is adaptive. Bonferroni would demand α = 0.01 per round, which nothing observed here approaches.
- The 24-case test set has been scored in **every** round (at least six recorded runs in `.omp/ratchet/realm-queen`), and the shipped text was selected partly on it. Reusing a holdout adaptively inflates its error rate without bound in general; Dwork et al. give the reusable-holdout / threshold-out construction that restores valid inference under reuse [(Dwork et al. 2015)](https://arxiv.org/abs/1506.02629). We do neither: the test number is a *selection* statistic, not an estimate.
- The 2/2 rule compounds it: "a case newly failing 2/2" is a maximum over noisy flips, so it fires on text changes with no relation to the rule behind them. Case 208 in the shipped PR is exactly that (fails on reply length, flips with any text, no line targets it).

### 3.6 Bookkeeping defects found while checking (no re-runs performed)

1. **The "median" figures are arithmetic means.** `op-main`: mean output tokens 998.7, per-rep means 1033.7 / 963.6 — PR #19 reports "999 (1034 / 964)". `op-r4`: mean 959.2, per-rep 983.2 / 935.3 — reported as "959 (983 / 935)". `op-r2`: mean 1008.6 — reported as "1009". True medians are 951, 866 and 888.5.
2. **The shipped PR mixes two runs.** The grade row (train 80/82, test 44/48) reproduces `op-r2` exactly; the token row (959; 983/935) reproduces `op-r4` exactly. No single recorded run has both: `op-r4` scores 82/82 train and 42/48 test, `op-r2` averages 1008.6 output tokens.
3. **The baseline does not reproduce.** PR #19 states `main` at 73/82 and 40/48; the recorded baseline run (`op-main`, same case file, same split) scores **74/82 and 39/48**. One pass moved in each direction, unexplained.
4. **"Opus only" runs are 126–129/130 Opus.** Every `op-*` run contains 1–4 `cc-sonnet-5-5` rows, in runs reported as single-family.

Each is small. Together they mean the ratchet cannot currently reproduce its own headline table from its own records, which is the precondition for trusting any optimiser built on top of it.

---

## 4. Eval validity

**Regex graders produce both false positives and false negatives.** Case 8's `no_call` guard matches the string `tab close` anywhere in a bash command; a *read-only* `grep -rn "… tab close" src/realm` tripped it, failing a transcript in which the queen neither asked nor closed a tab. The scorer reads `normalize()`d command text (heredoc bodies dropped, `$VAR` expanded) but still matches raw substrings against it — `_matches` in `harness.py` is `re.search(spec["match"], _text(call))`. The general problem is documented: rule-based trajectory evaluation **underreports success** in web-agent benchmarks, because rules miss successful trajectories they were not written for [(AgentRewardBench, Lù et al. 2025)](https://arxiv.org/abs/2504.08942).

**LLM judges need their own validation.** AgentRewardBench evaluated 12 judges over 1302 expert-reviewed trajectories: **no single LLM judge excels across all benchmarks**, so a judge is a component to be validated, not a drop-in replacement. Strong judges do correlate with humans well when used for comparison — >80% agreement, the same as human–human — but they carry position, verbosity and self-enhancement biases that must be designed around [(Zheng et al. 2023)](https://arxiv.org/abs/2306.05685).

**Single-text measurement is fragile.** Meaning-preserving prompt-format changes move accuracy by **up to 76 points** on LLaMA-2-13B, and format rankings correlate only weakly across models [(Sclar et al. 2023)](https://arxiv.org/abs/2310.11324). Our ±2-pass A/A is mild by comparison, but the paper's recommendation applies: report a range across plausible renderings, not one sample.

**Design distribution shift is our largest validity hole.** The cases that matter in real sessions had none in the set; the user's judgement after 73→80 was "no visible change", and they are right — the measured construct (65 scripted, mostly-saturated prompts) is not the construct he cares about (delegation, deciding rather than asking, in live sessions). Both vendor guides name this as the primary anti-pattern: OpenAI lists "biased design: creating eval datasets that don't faithfully reproduce production traffic patterns" and recommends logging production data specifically so it can be mined into cases [(OpenAI, Evaluation best practices)](https://developers.openai.com/api/docs/guides/evaluation-best-practices); Anthropic's is "be task-specific: design evals that mirror your real-world task distribution", and — directly relevant to the sample-size problem — "prioritize volume over quality: more questions with slightly lower signal automated grading is better than fewer questions with high-quality human hand-graded evals" [(Anthropic, Define success criteria and build evaluations)](https://platform.claude.com/docs/en/test-and-evaluate/develop-tests).

**What the benchmark literature says a trajectory eval needs.**
- Execute and check the *end state*, not the reply: SWE-bench grades by running the repository's `FAIL_TO_PASS` and `PASS_TO_PASS` tests. Its 2294 auto-collected tasks were then re-validated by annotators: **68.3% of samples were filtered out**, 61.1% for unit tests that could unfairly reject a valid solution and 38.3% for underspecified issue text, producing the 500-sample SWE-bench Verified [(OpenAI, SWE-bench Verified)](https://openai.com/index/introducing-swe-bench-verified/).
- Measure reliability with k trials: tau-bench's pass^k exposes inconsistency a single trial hides (retail: pass^1 <50%, pass^8 <25% for gpt-4o). Our 2 reps cannot express this at all.
- Analyse as an experiment, not a score: paired differences exploit the correlation in case difficulty across two systems and are a "free" variance reduction; cluster standard errors when cases share a family; run a power analysis before choosing n [(Miller 2024)](https://arxiv.org/abs/2411.00640). Clustered standard errors on real evals are **over three times** the naive ones, which is exactly our structure (14 families, 1–9 cases each).

---

## 5. Recommendation

### 5.1 The pipeline

**Step 1 — Cases from real sessions, with a target size.** Mine `~/.omp/agent/sessions/*.jsonl` for turns where the queen did something the user called wrong, keeping the real prompt, the real `fetch_inbox` payload and the real tool sequence as the fixture. Each case carries: the rule it violates, the observable that proves violation, and the family. Target **130 cases** if we accept ~5 pp resolution, **440** if we want ~2.6 pp (§3.4). Do not grow the set with paraphrases of existing cases; grow it with new behaviours — the current set's 54/65 saturation is the binding constraint.

**Step 2 — Graders in three tiers, each validated.**
1. *Hard prohibitions* (no typing into the queen's pane, no `retire_agent` by hand): deterministic, but match **structured arguments**, not free text — `tool == "bash"` plus a parsed command, not a substring of the command. This alone removes the case-8 class of false positive.
2. *State assertions* (`set-state` reaches `blocked` then `assigned`): deterministic already, keep.
3. *Judgement* ("did she decide or ask?", "did she delegate?"): rubric LLM judge over the trajectory, with a 50-trajectory human-labelled calibration set, two judge calls per trajectory, majority vote. Report judge–human agreement per family; a judge under ~0.8 agreement is a broken instrument, not a finding. AgentRewardBench is the precedent for doing this before trusting scores.

**Step 3 — Analysis: paired, per-case, with intervals.** Both texts on the same cases, same reps. Primary metric: mean per-case pass rate difference with a bootstrap CI clustered by family. McNemar only on cases **pre-specified** for the round. Report the count of cases changed, not just the aggregate. With 41 cases the design cannot resolve <10 pp; either say so in the PR or grow the set (§3.4).

**Step 4 — Split discipline.** A fixed test set touched **once per shipped PR**; every intermediate round is measured on train only. If the test set must be reused, use a threshold-out/reusable-holdout scheme rather than reporting the max [(Dwork et al. 2015)](https://arxiv.org/abs/1506.02629). Grow the test set by mining new families, never by re-splitting after seeing results.

**Step 5 — Optimiser: GEPA, at ratchet granularity.** Once steps 1–4 hold, run GEPA over `SKILL.md` with a feedback function that receives the failing trajectory and the rule text, emitting "which rule was misread and how". Budget: 65 cases × 2 rollouts per round = 130 samples ≈ **$3.4** at list price; a 5-round climb ≈ **$17**. Select on the Pareto frontier over train; accept on the held-out test once. Keep the human acceptance step: the ratchet's strength is that each shipped change is attributable to one rule, and GEPA's Pareto frontier preserves that property (it emits candidate *edits*, not one opaque winner).

**Step 6 — Report tokens honestly.** Median **and** mean **and** the per-rep range, on identical text. Our own A/A shows the per-rep medians differ 5% between reps (985 vs 937 on `op-main`), so a +5% token cap is inside the noise: widen it to the observed spread, or report total output tokens for the round beside the per-row figures.

### 5.2 Cost, measured

Per full round (65 cases × 2 reps), list prices for Claude Opus 5.5 ($4/M input, $0.20/M cache read, $20/M output) [(Anthropic pricing)](https://platform.claude.com/docs/en/about-claude/pricing):

| run | input | cache read | output | cost |
|---|---|---|---|---|
| `op-main` (baseline) | 42,434 | 3,333,363 | 129,828 | **$3.43** |
| `op-r2` (branch) | 42,398 | 3,344,330 | 131,113 | **$3.46** |

Scaling: 65 × 8 reps ≈ $13.70/round; 130 × 2 ≈ $6.90; 130 × 8 ≈ $27.40; 440 × 2 ≈ $23.20. The current $20 subject budget is **5–6 rounds of the present design** or **less than one round of a design that can see a 2.5 pp effect**.

### 5.3 Order of work

1. Fix the three bookkeeping defects (§3.6) — they are bugs, not research.
2. Replace free-text regex guards with parsed-argument guards (case 8).
3. Mine ~70 new cases from sessions into the least saturated families, reaching 130.
4. Add the rubric judge with its calibration set; publish judge–human agreement.
5. Re-baseline; then, and only then, run GEPA on the enlarged set.

### 5.4 Where the evidence is thin

- **No published study optimises a 14 KB behavioural skill prompt for a multi-turn tool agent.** GEPA's evaluation uses prompts of a few hundred tokens on benchmarks with programmatic metrics; ACE evolves contexts for agents but its published gains come from AppWorld-style tasks with verifiable end states. Extrapolating either to a prose skill read by a general coding agent is an inference, not a result. Marked as such: **[INFERENCE]**.
- **The power numbers are model-based.** The Beta fit comes from 65 cases × 2 reps; the MDE range (34–57 pp nominal) reflects that uncertainty, not measurement error in the arithmetic.
- **We have one baseline/branch pair.** The run-to-run variance *of the effect* is unmeasured; the A/A figures estimate per-run noise only.
- **The three bookkeeping defects were found by recomputation from `results.jsonl`; I did not re-run any eval**, so I cannot say whether the PR's numbers came from a later re-grade against an unchanged case file. Either way the table does not match any single recorded run, which is the defect.

---

## References

1. Zhou et al., *Large Language Models Are Human-Level Prompt Engineers* (APE), arXiv:2211.01910. https://arxiv.org/abs/2211.01910
2. Yang et al., *Large Language Models as Optimizers* (OPRO), arXiv:2309.03409. https://arxiv.org/abs/2309.03409
3. Pryzant et al., *Automatic Prompt Optimization with "Gradient Descent" and Beam Search* (ProTeGi/APO), arXiv:2305.03495. https://arxiv.org/abs/2305.03495
4. Prasad et al., *GrIPS: Gradient-free, Edit-based Instruction Search*, arXiv:2203.07281. https://arxiv.org/abs/2203.07281
5. Guo et al., *EvoPrompt*, arXiv:2309.08532. https://arxiv.org/abs/2309.08532
6. Fernando et al., *Promptbreeder*, arXiv:2309.16797. https://arxiv.org/abs/2309.16797
7. Yuksekgonul et al., *TextGrad: Automatic "Differentiation" via Text*, arXiv:2406.07496. https://arxiv.org/abs/2406.07496
8. Khattab et al., *DSPy*, arXiv:2310.03714. https://arxiv.org/abs/2310.03714
9. Opsahl-Ong et al., *Optimizing Instructions and Demonstrations for Multi-Stage Language Model Programs* (MIPRO), EMNLP 2024, arXiv:2406.11695. https://arxiv.org/abs/2406.11695
10. Agrawal et al., *GEPA: Reflective Prompt Evolution Can Outperform Reinforcement Learning*, arXiv:2507.19457. https://arxiv.org/abs/2507.19457
11. Zhang et al., *Agentic Context Engineering: Evolving Contexts for Self-Improving Language Models* (ACE), arXiv:2510.04618. https://arxiv.org/abs/2510.04618
12. Yao et al., *τ-bench: A Benchmark for Tool-Agent-User Interaction in Real-World Domains*, arXiv:2406.12045. https://arxiv.org/abs/2406.12045
13. Jimenez et al., *SWE-bench: Can Language Models Resolve Real-World GitHub Issues?*, arXiv:2310.06770. https://arxiv.org/abs/2310.06770
14. Lù et al., *AgentRewardBench: Evaluating Automatic Evaluations of Web Agent Trajectories*, arXiv:2504.08942. https://arxiv.org/abs/2504.08942
15. Zheng et al., *Judging LLM-as-a-Judge with MT-Bench and Chatbot Arena*, arXiv:2306.05685. https://arxiv.org/abs/2306.05685
16. Sclar et al., *Quantifying Language Models' Sensitivity to Spurious Features in Prompt Design*, arXiv:2310.11324. https://arxiv.org/abs/2310.11324
17. Miller, *Adding Error Bars to Evals: A Statistical Approach to Language Model Evaluations*, arXiv:2411.00640. https://arxiv.org/abs/2411.00640
18. Anthropic, *A statistical approach to model evaluations* (summary of 17, incl. clustered standard errors and paired-difference analysis). https://www.anthropic.com/research/statistical-approach-to-model-evals
19. Dwork et al., *Generalization in Adaptive Data Analysis and Holdout Reuse*, arXiv:1506.02629. https://arxiv.org/abs/1506.02629
20. Anthropic, *Define success criteria and build evaluations*. https://platform.claude.com/docs/en/test-and-evaluate/develop-tests
21. OpenAI, *Evaluation best practices*. https://developers.openai.com/api/docs/guides/evaluation-best-practices
22. Anthropic, *Pricing* (Claude Opus 5.5: $4/M input, $0.20/M cache read, $20/M output). https://platform.claude.com/docs/en/about-claude/pricing
23. OpenAI, *Introducing SWE-bench Verified* (human validation of 1,699 samples; 68.3% filtered; 500 kept). https://openai.com/index/introducing-swe-bench-verified/

Run records cited throughout: `~/.omp/ratchet/realm-queen/{op-main,op-r2,op-r4}/results.jsonl`. Statistics: `docs/research/power_analysis.py` in this report's directory.
