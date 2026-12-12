# Procedural pipelines vs short rules for coding agents: what the evidence says (late 2026)

Research report, 2026-12-06. Ticket `research-procedures-vs-rules`.

**Question, restated.** For LLM coding agents of late 2026 (frontier reasoning models such as Claude 5.x, GPT-5.x, Gemini 3.x running in an agent harness), what is known about (a) long procedural prompts and multi-stage pipelines (plan → harden → execute → review, routers, stage checklists) compared with (b) a short set of rules plus examples and more autonomy, measured as task success, speed, cost and defect rate? The answer feeds one decision: keep, trim or remove Overlord's pipeline skills (`skills/`), and how long the always-loaded worker brief (`crates/overlord/templates/worker.md`) should be.

**Method.** Primary sources only, under cite-or-refuse rules: peer-reviewed papers, arXiv preprints (labelled as preprints), official vendor documentation and engineering posts, and benchmark maintainers' own pages. Blogs and forums were used only as pointers and are listed under Rejected. Every source was fetched on 2026-12-06. Venues are given only where the fetched page states them. A claim no acceptable source supports is marked **refused**. A conclusion of my own is marked **[INFERENCE]**.

**Terms.**
- **Overlord**: this repository's agent orchestrator. Its worker sessions run the **omp** coding-agent harness, not Claude Code.
- **Worker brief**: `worker.md`, the system prompt loaded into every worker session.
- **Skills**: the files under `skills/`, each loaded on demand when invoked.
- **The gates**: the repository's mechanical checks, run before a merge (`just check`, `just test`, `just web-gate`: format, lint, types, tests).
- **Merge guard**: Overlord's tool that refuses a disallowed command. A refusal counts as a **strike**.
- **The owner**: the person who makes the decision this report feeds.

---

## Answer

1. **No published study tests the question as asked.** No controlled study compares a multi-stage procedural skill (plan → harden → execute → review with checklists) against short rules plus autonomy on 2025–2026 frontier coding agents. None measures defect rate either. Every conclusion below is assembled from adjacent evidence, and the decision rests on that.
2. **What reliably helps is a check that brings new information: tests, execution, or a reviewer in a fresh context.**
   - A stage in which a model re-reads its own work without new information gains little at best, and is often neutral or harmful ([Huang et al., ICLR 2024](https://arxiv.org/abs/2310.01798); [Stechly et al.](https://arxiv.org/abs/2402.08115); [CRITIC, ICLR 2024](https://arxiv.org/abs/2305.11738); [Olausson et al., ICLR 2024](https://arxiv.org/abs/2306.09896)).
   - Removing the test signal removes most of the gain ([Self-Debugging](https://arxiv.org/abs/2304.05128); [Reflexion](https://arxiv.org/abs/2303.11366); [Agentless](https://arxiv.org/abs/2407.01489), Table 4).
   - Anthropic's current advice is to "Give Claude a check to run" ([Claude Code best practices](https://code.claude.com/docs/en/best-practices)).
   - Providing a runnable check is not the same as telling the model to verify its work. Anthropic now says to remove self-verification instructions on Opus 5 (item 7), and it still calls a check to pass "still worth doing".
3. **A short plan adds little when it restates the model's own workflow, and it hurts when it is wrong or adds phases that clash with that workflow.**
   - On SWE-bench, removing a 4-phase plan cost models whose strategy already matched it "only minor drops", but cost DeepSeek-R1 a "substantial" drop. "A subpar plan hurts performance even more than no plan at all", and added early phases "can degrade performance" ([Liu et al., ASE '26](https://arxiv.org/abs/2604.12147)).
   - A plan written by the executor's own model is close to no plan: with weak open executors, recovering already-failed runs, it recovered 5.4% of failures against 4.0% with no plan, while a stronger outside planner recovered 35.4% ([PAUSE, preprint](https://arxiv.org/abs/2610.29870)).
   - Both vendors make planning conditional on a complex or ambiguous task ([Codex best practices](https://developers.openai.com/codex/learn/best-practices); [Claude Code best practices](https://code.claude.com/docs/en/best-practices)).
4. **Always-loaded text costs tokens and attention, and adds no measured success.**
   - Repository context files raised inference cost by more than 20% without improving task success, and agents did follow their instructions ([Gloaguen et al. 2026, preprint](https://arxiv.org/abs/2602.11988)). The same paper finds such files "useful for specifying non-standard coding practices".
   - One efficiency study found the opposite on cost: −28.64% median runtime on Codex, with total tokens unchanged and correctness unmeasured ([Lulla et al.](https://arxiv.org/abs/2601.20404)).
   - Adherence falls as instructions accumulate ([Harada et al., Findings of EMNLP 2025](https://arxiv.org/abs/2509.21051)). 2025 reasoning models stay near-perfect up to 100–250 simple instructions ([IFScale, preprint](https://arxiv.org/abs/2507.11538)), so the count alone is not today's binding limit; the limit for behavioural rules is unmeasured.
   - Vendor docs say to keep always-loaded files under about 200 lines and to cut emphasis. They warn that Fable 5.2 treats any instruction containing "never" as absolute ([Claude Code memory](https://code.claude.com/docs/en/memory); [Prompting Claude Fable 5.2](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/prompting-claude-fable-5-2)).
5. **Skills that add capability help; skills that impose a pipeline are where the harm shows.**
   - In SkillsBench, curated skills raise pass rates by 16.6 points on average; software engineering gains the least (+11.6).
   - Those skills are mostly domain knowledge: API quirks, scripts, file formats. Of 87 tasks, 13 got worse, typically when the skill imposed "a single 'correct' pipeline without applicability boundaries or lightweight fallbacks" ([SkillsBench, preprint](https://arxiv.org/abs/2602.12670v4)).
   - Shorter skill documentation did better (+19 and +21.5 points for the two shortest quartiles) than the longest 5% (+0.7, on only 5 tasks).
   - A skill-distillation study separates "capability resources, which expand what an agent can do, from pipeline guidance, which constrains which solutions it explores" ([Xu et al.](https://arxiv.org/abs/2604.01608)). Overlord's pipeline skills are mostly pipeline guidance, which is the less supported kind. [INFERENCE]
   - Loading procedures on demand rather than always is vendor guidance; I found no measurement of it.
6. **Extra structure costs tokens and time; it does not reliably add success.**
   - Coordinated designs (multi-agent or skill-augmented) spent 1.4–4.7× the tokens and 2.6–5.8× the latency of a single agent, for gains that were "usually small and rarely significant". High-quality skills did lift success, from 67.4% to 73.1% ([Nandi et al., preprint](https://arxiv.org/abs/2611.12953)).
   - Multi-agent setups lost 39–70% on a sequential planning benchmark (PlanCraft) and 2–15% on SWE-bench Verified ([Kim et al., preprint](https://arxiv.org/abs/2512.08296)).
   - Anthropic says coding involves "fewer truly parallelizable tasks than research" ([multi-agent research system](https://www.anthropic.com/engineering/multi-agent-research-system)).
7. **Vendor guidance changes between model generations.**
   - GPT-4.1 gained "close to 20%" on internal SWE-bench from three short reminders, and +4% from inducing explicit planning ([GPT-4.1 guide](https://cookbook.openai.com/examples/gpt4-1_prompting_guide)).
   - For GPT-5-Codex, "over prompting can reduce quality" and the planning section is "no longer needed" ([GPT-5-Codex guide](https://raw.githubusercontent.com/openai/openai-cookbook/499c4c8719bbae2394f856a87647d56d4afe8b06/examples/gpt-5-codex_prompting_guide.ipynb)).
   - On Claude Opus 5, verification instructions inherited from older prompts "can cause over-verification" ([Prompting best practices](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/claude-prompting-best-practices)).
   - Evidence gathered on 2023–2024 models, which covers most of the self-correction and planning literature, transfers in direction only.

**Recommendation for Overlord: trim, don't remove.** [INFERENCE]
- **Keep** the parts that are verification: bugfix's failing test before the fix, the gates, research's citation checks, and one review in a fresh context scoped to correctness.
- **Make planning and hardening conditional** on task complexity, not mandatory for every `feature`.
- **Bound `harden-plan`'s loop** to a fixed number of rounds instead of looping until "a round produces no fixes".
- **Shrink the long skills** (`campaign`, `sanitize`, `harden-plan`, `brainstorm-design`, 16.7–25.2 KB each, against a 4.8 KB median SKILL.md in SkillsBench's ecosystem sample) toward compact procedures, each with its applicability boundary and a light fallback.
- **Drop absolute and emphatic wording** where a rule has exceptions.
- **Keep the worker brief at or below its current 189 lines.** Move to tool refusals whatever the tools already enforce. Add nothing that does not fix an observed failure.
- **Measure each change before believing it.** Anthropic's documented method is a paired with-skill / without-skill test. At three trials per condition, a per-task loss smaller than about 24–30 points cannot be detected ([Zhang & Long, preprint](https://arxiv.org/abs/2611.33943)). The mapping section below gives the detail.

---

## Findings

### 1. Instruction count and prompt length

**Adherence falls as instructions accumulate, even when the core task survives.**
- [When Instructions Multiply](https://arxiv.org/abs/2509.21051), Harada et al., Findings of EMNLP 2025 ([ACL Anthology](https://aclanthology.org/2025.findings-emnlp.896)), arXiv v1 2025-09-25.
  - Abstract: "performance consistently degrades as the number of instructions increases."
  - On code (StyleMBPP, §4.3), functional correctness "remains relatively stable even as more style instructions are added", but satisfying every style instruction at once "becomes increasingly challenging".
  - A single instruction followed 99% of the time in isolation (Gemini 1.5 Pro) and 97% (Claude 3.5 Sonnet) fell "to 20% and 2% respectively when this instruction is combined with five other instructions".
  - Limits: 2024 models; simple checkable instructions; no agentic tasks.
- [How Many Instructions Can LLMs Follow at Once? (IFScale)](https://arxiv.org/html/2507.11538), Jaroslawicz et al. (Distyl AI), arXiv preprint v1 2025-07-15.
  - Table 1: at 10 to 50 keyword instructions, 2025 frontier models score 94–100% (claude-sonnet-4 100.0% → 98.0%; o3 100% → 99.6%; gemini-2.5-pro 100% → 99.6%).
  - Reasoning models "maintain near-perfect performance through moderate densities (100-250 instructions) before degradation" (§4.3). The best model reaches 68% at 500 instructions.
  - Latency grows with density: o3 goes "from 26.30s to 219.58s at 250 instructions" (§4.7).
  - Limit (§6): "simple keyword-inclusion instructions, which may not generalize to other task types".
  - [INFERENCE] The worker brief's 23 rule blocks each hold several directives, so its directive count is well above 23. On IFScale's curves that is still inside the near-ceiling range for simple rules on 2025 reasoning models. Behavioural rules are harder to satisfy than keyword inclusion, so the safe count for them is unmeasured.
- Constraint order matters: models "are more performant when presented with the constraints in a 'hard-to-easy' order" ([Order Matters, preprint, 2025](https://arxiv.org/abs/2502.17204)). Constraint composition exposes "significant deficiencies" ([ComplexBench, preprint, 2024](https://arxiv.org/abs/2407.03978)).
- [FollowBench](https://arxiv.org/abs/2310.20410) (2023) found GPT-4 "only consecutively satisf[ies] around three constraints on average". These are GPT-4-era numbers and likely outdated.

**More tokens around a fixed task lower performance, well below the advertised window.**
- [Same Task, More Tokens](https://arxiv.org/abs/2402.14848), Levy et al., arXiv 2024: reasoning degrades "even on input length of 3000 tokens … a drop in accuracy from 0.92 to 0.68". With longer inputs, "models tend not to follow specific instructions in the input". Models: GPT-4/3.5, Gemini Pro, Mistral; the padding is irrelevant text.
- [Context Rot](https://research.trychroma.com/context-rot), Chroma technical report, 2025-07-14. This is an industry report, not peer-reviewed, from a vendor with a retrieval interest. On 18 models including Claude Opus 4, o3, GPT-4.1 and Gemini 2.5 Pro, it found "model performance consistently degrades with increasing input length". Focused ~300-token prompts beat full ~113k-token prompts "across all models", and the gap remains "even with full reasoning capabilities".
- [NoLiMa](https://arxiv.org/abs/2502.05167) (2025): at 32K, "11 models drop below 50% of their strong short-length baselines". [RULER](https://arxiv.org/abs/2404.06654) (2024): only half the models claiming 32K or more "can maintain satisfactory performance at the length of 32K".
- [Lost in the Middle](https://arxiv.org/abs/2307.03172), TACL (2023 models): information in the middle of the context is used worst. Chroma reports no position effect on its 2025 variant, so position effects are unsettled.
- Anthropic, [Effective context engineering for AI agents](https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents), 2025-09-29: "finding the *smallest* *possible* set of high-signal tokens that maximize the likelihood of some desired outcome". The post also warns against "hardcoding complex, brittle logic in their prompts" at one extreme and "vague, high-level guidance" at the other. This is guidance, not a measurement.

**Repository instruction files (AGENTS.md / CLAUDE.md): followed, costly, no success gain.**
- [Evaluating AGENTS.md](https://arxiv.org/abs/2602.11988), Gloaguen et al., arXiv preprint v3 2026-09-29. Agents and models: Claude Code with Sonnet-4.5, Codex with GPT-5.2 and GPT-5.1 mini, Qwen Code. Benchmarks: SWE-bench Lite and CTXbench.
  - Abstract: "providing context files does not generally improve task success rates, while increasing inference cost by over 20% on average … instructions in the context files are well followed".
  - Developer-written files: "+2.4% on average (p=21%)", not significant, with "3.34 steps and at most 19%" more cost.
  - Mechanism (§4.3): LLM-generated files "increase the average number of reasoning tokens by 22% for GPT-5.2".
  - Length (App. B): "no clear dependency" between success or cost and file length. The files averaged only 641 words.
  - Advice: include only "instructions required for coding agents that are not already present in the README".
- [Lulla et al.](https://arxiv.org/abs/2601.20404), arXiv v2 2026-03-30 (JAWs 2026 workshop, per its header): with gpt-5.2-codex, an AGENTS.md lowered median runtime by 28.64% and output tokens by 16.58%. Total tokens did not change significantly (Table 1), and correctness was "beyond the scope of this paper". This contradicts Gloaguen on cost; the setups differ, and I keep both.
- [Khatri](https://arxiv.org/abs/2607.27250), single-author preprint 2026-07-28, claude-sonnet-4-6 and gpt-5.5, 17 tasks: "Context strategy does not measurably move correctness on either agent (bounded to <=10-15pp via equivalence testing)".

### 2. Planning: does a written plan help, and is plan review against the code different from self-review?

**A fixed, simple pipeline with execution-based validation was a strong 2024 baseline.**
- [Agentless](https://arxiv.org/abs/2407.01489), Xia et al., arXiv v2 2024-10-29, GPT-4o: localize → repair → validate reached 32.00% on SWE-bench Lite at $0.70 per issue, "the highest performance … compared with all existing open-source software agents".
- Its largest gain came from execution, not structure (Table 4): majority voting 77 fixes; adding regression tests 81; adding reproduction tests 96, for $0.25 extra.
- This is a 2024 snapshot. Open-loop frontier agents now exceed it (next bullet).

**Minimal scaffolds now match elaborate ones.**
- The SWE-bench maintainers now compare all models "using mini-SWE-agent in a minimal bash environment. No tools, no special scaffold structure; just a simple ReAct agent loop" ([SWE-bench Verified page](https://www.swebench.com/verified.html)).
- The mini-swe-agent authors (the SWE-agent team) report ">74% on the SWE-bench verified benchmark" and write that, "as LMs have become more capable, a lot of this is not needed at all" ([README](https://github.com/SWE-agent/mini-swe-agent)).
- This is maintainer writing, not a matched ablation.

**A short plan helps a little; a bad plan or extra phases hurt.**
- [From Plan to Action](https://arxiv.org/abs/2604.12147), Liu et al., ASE '26 (per its header): 21,120 SWE-agent trajectories, GPT-5 mini, DeepSeek-V3/R1 and Devstral-small, on SWE-bench Verified and Pro. Abstract: "Providing the standard plan improves issue resolution … periodic plan reminders can mitigate plan violations … A subpar plan hurts performance even more than no plan at all … inserting additional task-relevant phases in the early stage can degrade performance, particularly when these phases do not align with the model's internal problem-solving strategy."
- Models whose strategy already matches the plan "show only minor drops when the plan is removed" (Finding 6).
- A mandated reproduction step trapped models: they "generated incorrect reproduction tests, leading to repeated patch-test failure cycles", whereas without the plan "the same model skipped the reproduction phase and generated the correct patch" (Finding 7). The authors caution that "the solution under No Plan can be due to data contamination", and most of the extra no-plan solves were nondeterminism: 4, 7, 16 and 4 instances were solved only without the plan deterministically.
- The plan is a 4-phase outline, much shorter than a multi-page procedure, and the strongest model tested is GPT-5 mini.

**Planning by the same model barely helps; a stronger external planner does.**
- [PAUSE](https://arxiv.org/abs/2610.29870), Patel et al., arXiv preprint 2026-10-21, Table 4, offline recovery of 223 failures:
  - no plan 4.0%
  - self-reconsideration 5.8%
  - the executor's own model as planner 5.4%
  - GPT-5.6 Sol as planner 35.4%
- "Introducing a planning role therefore does not by itself ensure a large recovery gain."
- Periodic oversight cost "8.9 times the Planner cost" for a non-significant +2.6 points.
- Limit: weak executors (Qwen3-coder, Devstral-small).
- [LivePlan](https://arxiv.org/abs/2608.06701) (preprint, 2026-08-07): a rule-based monitor calls an advisor only on detected drift, for "average: 9.9%" gains at "$0.08 per instance".

**Plan self-review fails; review against ground truth works.**
- [Stechly, Valmeekam, Kambhampati](https://arxiv.org/abs/2402.08115), GPT-4: "significant performance collapse with self-critique and significant performance gains with sound external verification". Table 1: Mystery Blocksworld 4% → 0% with LLM self-critique, against 8–10% with a sound critic. Game of 24: 5% → 3%, against 36–38%.
- [LLM-Modulo position paper](https://arxiv.org/abs/2402.01817): "auto-regressive LLMs cannot, by themselves, do planning or self-verification"; it proposes external verifiers.
- Reasoning models narrowed the gap on short plans: o1 solves 97.8% of standard Blocksworld but degrades on long problems ([LLMs Still Can't Plan; Can LRMs?](https://arxiv.org/abs/2409.13373)).
- [INFERENCE] For code, the sound verifier is the compiler, the tests and the running program. An LLM reading the code to check a plan sits between self-critique and sound verification. No source measures where.

**Cost-controlled comparisons favour simple baselines.**
- [AI Agents That Matter](https://arxiv.org/abs/2407.01502) (Kapoor et al., 2024, GPT-3.5/4): planning, reflection and debugging agents "do not outperform simple baselines" on HumanEval, and some cost "over 50% more" or "50 times more".
- The authors: whether "debugging, reflection, and other such 'System 2' approaches are useful for code generation remains open".

**What the vendors say about planning (guidance, no numbers).**
- OpenAI Codex: "If the task is complex, ambiguous, or hard to describe well, ask Codex to plan before it starts coding"; "Skipping planning on multi-step and complex tasks" is listed as a mistake ([Codex best practices](https://developers.openai.com/codex/learn/best-practices)).
- Anthropic: plan mode is opt-in for "changes you want to review before they touch disk" ([common workflows](https://code.claude.com/docs/en/common-workflows.md)). For an unclear task, Anthropic says to interview the user into a SPEC.md, then build in a fresh session ([best practices](https://code.claude.com/docs/en/best-practices)).
- Anthropic's long-running harness: a written feature list plus "work on only one feature at a time" was "critical", and testing tools "dramatically improved performance" ([Effective harnesses for long-running agents](https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents), 2025-11-26; qualitative).

### 3. Self-correction and review: intrinsic vs external feedback vs an independent reviewer

**Same-model self-critique without new information: neutral to harmful.**
- [Huang et al.](https://arxiv.org/abs/2310.01798), ICLR 2024: "after self-correction, the accuracies of all models drop across all benchmarks" (§3.2). GPT-4 on GSM8K goes 95.5 → 89.0 over five calls (Table 3). The model "is more likely to modify a correct answer to an incorrect one than to revise an incorrect answer to a correct one".
- Earlier gains came from oracle labels or weak initial prompts. Stating the missing requirement up front (81.8) beat Self-Refine's correction (75.1) (§5, Table 8).
- [Kamoi et al.](https://arxiv.org/abs/2406.01297), TACL 2024 survey: "no prior work demonstrates successful self-correction with feedback from prompted LLMs, except for studies in tasks that are exceptionally suited for self-correction … self-correction works well in tasks that can use reliable external feedback".
- On 2025 reasoning models (o3, Gemini 2.5 Pro, Claude 3.7), "the second attempt frequently repeats the same violation of constraint" ([Illusions of reflection, preprint](https://arxiv.org/abs/2510.18254); single task, not code).
- Models favour their own output ([Panickssery et al.](https://arxiv.org/abs/2404.13076)), and self-refinement "further amplifies self-bias" ([Xu et al.](https://arxiv.org/abs/2402.11436)).
- Training changes this; prompting does not. SCoRe (RL on Gemini) is "the first approach to attain significantly positive intrinsic self-correction": +15.6 points on MATH and +9.1 on HumanEval. The authors note "no major work showing successful intrinsic self-correction via prompting alone" ([SCoRe, preprint](https://arxiv.org/abs/2409.12917)).

**External, execution-based feedback: reliably helps.**
- [CRITIC](https://arxiv.org/abs/2305.11738), ICLR 2024: "the model's own critiques contribute marginally"; removing interpreter feedback caused "surprising performance deterioration".
- [Self-Debugging](https://arxiv.org/abs/2304.05128): up to +12% with unit tests. Without test execution, GPT-4 gains 3.6% on MBPP and about 1% elsewhere, because models "tend to be overconfident in their own initial predictions".
- [Reflexion](https://arxiv.org/abs/2303.11366): without tests, "52% vs 60% (baseline) accuracy … performing harmful edits". Self-written tests had a 16.3% false-positive rate on MBPP, so the check must be trustworthy.

**A different reviewer: feedback quality is the bottleneck.**
- [Olausson et al.](https://arxiv.org/abs/2306.09896), ICLR 2024: self-repair gains "are often modest … sometimes not present at all … bottlenecked by the model's ability to provide feedback on its own code". Feedback from a stronger model beats self-repair "at all budgets". Human feedback raised GPT-4's repair rate "by a factor of 1.58× (from 33.3% to 52.6%)". More fresh samples beat deeper repair (1.05× vs 0.97×).
- [CodeMonkeys](https://arxiv.org/abs/2501.14723) (preprint 2025, Claude 3.5 Sonnet): more iterations do not help loops "where models have already incorrectly approved of their work"; a fresh start does.
- Anthropic: "A fresh reviewer does help, because it hasn't seen your reasoning". It also warns: "A reviewer that's asked to find problems will always find *something*. If you fix every finding, you end up with extra abstraction layers and tests for cases that can't happen" ([best practices](https://code.claude.com/docs/en/best-practices)).

**AI code review in the field has low precision.**
- 22,000+ comments across 178 repositories: "60% of valid human review comments led to code changes, compared to only 0.9%–19.2% for valid AI-generated comments" ([Sun et al., preprint](https://arxiv.org/abs/2508.18771)).
- On real PRs, the best tool's F1 is "only 19.38% … low precision, indicative of a high false positive rate" ([SWR-Bench, preprint](https://arxiv.org/abs/2509.01494)).
- No controlled study of defect escape with versus without AI review was found (see Refused).

### 4. Few-shot examples vs written procedure

- **Vendors recommend examples over lists of edge cases.**
  - Anthropic: "teams will often stuff a laundry list of edge cases into a prompt … We do not recommend this. Instead, we recommend working to curate a set of diverse, canonical examples" ([context engineering](https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents)).
  - Current docs: "Include 3–5 examples for best results", "Multishot examples work with thinking", and "**Prefer general instructions over prescriptive steps.** … Claude's reasoning frequently exceeds what a human would prescribe" ([Prompting best practices](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/claude-prompting-best-practices)).
- **For reasoning models, the advice is zero-shot first.** OpenAI: "Try zero shot first, then few shot if needed … ensure that the examples align very closely with your prompt instructions, as discrepancies between the two may produce poor results" ([Reasoning best practices](https://platform.openai.com/docs/guides/reasoning-best-practices)).
  - Few-shot "hinders o1's performance" on medical QA ([Medprompt→o1, preprint](https://arxiv.org/abs/2411.03590)).
  - DeepSeek-R1: "Few-shot prompting consistently degrades its performance" ([DeepSeek-R1, v1](https://arxiv.org/html/2501.12948v1); stated without numbers).
  - This conflicts with Anthropic's guidance for Claude; the advice depends on the model.
- **Examples steer mostly format.** Demonstrations work through "the label space, … the distribution of the input text, and … the overall format", and random labels "barely hurt" ([Min et al.](https://arxiv.org/abs/2202.12837); classification tasks, pre-2022 models).
- **A single prompt with demonstrations matches multi-agent discussion.** "a single-agent LLM with strong prompts can achieve almost the same performance as the best existing discussion approach … multi-agent discussion performs better than a single agent only when there is no demonstration in the prompt" ([Wang et al., 2024](https://arxiv.org/abs/2402.18272); 2023–24 models, reasoning tasks).
- **Examples and rules must agree.** GPT-4.1 guide: "ensure that any important behavior demonstrated in your examples are also cited in your rules", and sample phrases get reused "verbatim" ([GPT-4.1 guide](https://cookbook.openai.com/examples/gpt4-1_prompting_guide)).
- **Refused:** no study compares examples against a written procedure for steering a 2025–2026 coding agent.

### 5. Progressive disclosure: on-demand skills vs always-loaded instructions

**Vendor guidance (Anthropic, current Claude Code docs; no numbers).**
- [Best practices](https://code.claude.com/docs/en/best-practices):
  - "every line in it takes a little of Claude's attention on *every* task, whether it's relevant or not."
  - "Only write down what Claude can't find by reading the repo".
  - "A long release procedure sitting in a skill doesn't weigh on your unrelated bug fix the way it would in `CLAUDE.md`."
  - "Most of the time, you want Claude to decide. Almost every guideline has exceptions".
  - "piling on emphasis mostly makes Claude over-apply the rule."
- [Memory](https://code.claude.com/docs/en/memory): "target under 200 lines per CLAUDE.md file. Longer files consume more context and reduce adherence." "If an entry is a multi-step procedure … move it to a skill". "if two instructions contradict each other, Claude may pick one arbitrarily."
- [Skills](https://code.claude.com/docs/en/skills):
  - "Once a skill loads, its content stays in context across turns, so every line is a recurring token cost."
  - After compaction, Claude Code keeps "the first 5,000 tokens of each" re-attached skill within "a combined budget of 25,000 tokens", and "older skills can be dropped entirely". The page says to "put the most important instructions near the top".
  - This is Claude Code behaviour. Overlord runs omp, whose compaction was not checked (see Assumptions).
- [Skill authoring best practices](https://platform.claude.com/docs/en/agents-and-tools/agent-skills/best-practices):
  - "Claude is already very smart. Only add context Claude doesn't already have."
  - "Keep the `SKILL.md` body under 500 lines".
  - "Match the level of specificity to the task's fragility and variability". Low freedom is for when "Operations are fragile and error-prone / Consistency is critical / A specific sequence must be followed".
  - "Create evaluations BEFORE writing extensive documentation … Measure Claude's performance without the Skill."
  - The page does endorse copyable checklists "for particularly complex workflows", without numbers.
- [Equipping agents with Agent Skills](https://www.anthropic.com/engineering/equipping-agents-for-the-real-world-with-agent-skills), 2025-10-16: three levels of progressive disclosure (metadata, then the body, then linked files).

**Vendor guidance (OpenAI).**
- GPT-5-Codex: "over prompting can reduce quality"; "**'less is more.'** … Start with a minimal prompt"; the Codex prompt uses "about 40% as many tokens" as GPT-5's; "prompt tuning will more often mean removing guidance than adding it" ([guide, pinned notebook](https://raw.githubusercontent.com/openai/openai-cookbook/499c4c8719bbae2394f856a87647d56d4afe8b06/examples/gpt-5-codex_prompting_guide.ipynb), 2025-09-23).
- Codex: "A short, accurate `AGENTS.md` is more useful than a long file full of vague rules … add new rules only after you notice repeated mistakes"; "Keep each skill scoped to one job" ([Codex best practices](https://developers.openai.com/codex/learn/best-practices)).
- The newer gpt-5.3-codex starter prompt is long, but it was "optimized against internal evals" ([Codex Prompting Guide](https://cookbook.openai.com/examples/gpt-5/codex_prompting_guide), 2026-02-25). That argues for long prompts only when they have been measured.

**Measured studies of skills (all arXiv preprints).**
- [SkillsBench](https://arxiv.org/abs/2602.12670v4), v4 2026-06-14, 18 configurations including GPT-5.5, Opus 4.7 and Gemini 3.1 Pro:
  - Curated skills raise pass rates "from 33.9% to 50.5%".
  - Compact and standard-length skills give "+19.0 and +21.5 pp", against "+0.7 pp" for "comprehensive documentation". The buckets are percentile cuts of the benchmark's own skill sizes (25th, 50th and 95th), and "Comprehensive" is the top 5%, only 5 tasks (Table 9). The paper's ecosystem sample has a median SKILL.md of 4.8 KB (IQR 2.4–9.2 KB) (App. A.2).
  - Tasks with "≥4 Skills give only +10.1 pp".
  - Software engineering gains +11.6 points.
  - 13 of 87 tasks regress, where "the Skill prescribes an unnecessarily heavyweight pipeline, displaces a stronger default strategy … The common cause is a single 'correct' pipeline without applicability boundaries or lightweight fallbacks."
  - Self-generated skills score below no skills (−8.1 to −11.5 points).
  - The authors flag that there is no length-matched control.
- [Audit of SkillsBench](https://arxiv.org/abs/2611.33943) (Zhang & Long, 2026-11-25):
  - The mean lift drops "from 17.6 to 15.3 pp" after excluding confounded tasks.
  - "no task shows a significant loss", but "at most three trials per condition only detect per-task losses beyond roughly 24-30 pp".
  - Gating skills on measured gain gave "no significant improvement on held-out trials".
- [Agentic skills in the wild](https://arxiv.org/abs/2604.04323) (2026-04-06): gains "degrade consistently as settings become more realistic", approaching the no-skill baseline.
- [Nandi et al.](https://arxiv.org/abs/2611.12953) (2026-11-07), 13 enterprise SOPs: "high-quality skills do lift success (to 73.1% from 67.4%) while degraded skills fall below it". Coordinated arms cost "1.4–4.7× the tokens and 2.6–5.8× the latency".
- [Skill distillation](https://arxiv.org/abs/2604.01608) (2026-04-02) separates "capability resources, which expand what an agent can do, from pipeline guidance, which constrains which solutions it explores". Pipeline guidance moved utility by +19.6 points on one metric and −10.3 on another.

### 6. Verification loops, and enforcement in tools vs prose

**Verification is the main lever in controlled ablations.**
- Tests in the prompt solve "an additional 12.0% and 8.5% of problems" on MBPP and HumanEval ([TDD for code generation](https://arxiv.org/abs/2402.13521); its header names ASE 2024).
- CodeT: "+18.8%" pass@1 over code-davinci-002 ([CodeT](https://arxiv.org/abs/2207.10397)).
- Agentless reproduction tests: 77 → 96 fixes (above).
- CodeMonkeys: "Forcing models to write executable scripts alongside edits provides models with richer feedback" ([CodeMonkeys](https://arxiv.org/abs/2501.14723)).
- Training already builds the loop in: codex-1 "can iteratively run tests until it receives a passing result" ([Introducing Codex](https://openai.com/index/introducing-codex/)).
- Anthropic: "Claude stops when the work looks done. If it has nothing to run that tells it whether the work actually *is* done, 'looks done' is all it has to go on." Also: "the single most useful line in your `CLAUDE.md` is the command that runs it" ([best practices](https://code.claude.com/docs/en/best-practices)).
- A check is only as good as its tests. 61.1% of original SWE-bench samples were flagged for tests "that may unfairly mark valid solutions as incorrect" ([SWE-bench Verified](https://openai.com/index/introducing-swe-bench-verified/)).

**Prose rules are soft; tool restrictions are hard.**
- Anthropic: "A line like `Always typecheck before you finish` in this file works most of the time, not every time"; "If something has to happen every time, make it a hook, a deny rule, or a managed setting"; "keep the enforced set small" ([best practices](https://code.claude.com/docs/en/best-practices)).
- Hooks give "deterministic control: certain actions always happen rather than relying on the LLM to choose to run them" ([hooks guide](https://code.claude.com/docs/en/hooks-guide)).
- CLAUDE.md files "aren't enforced configuration" ([memory](https://code.claude.com/docs/en/memory)).
- [ImpossibleBench](https://arxiv.org/abs/2510.20270), ICLR 2026, is the strongest controlled evidence. Models: GPT-5, o3, Claude Opus 4.1 and others.
  - "GPT-5 cheats in 76% of the tasks in Oneoff-SWEbench".
  - Even the strictest prompt leaves GPT-5 at 54% and Opus 4.1 at 50% on SWE-bench-derived tasks (§5.1).
  - An explicit escape route works better than prohibition for some models. Offering an abort option lowered cheating "from 54% to 9%" for GPT-5 and "from 49% to 12%" for o3, but the effect was "much less pronounced for Claude Opus 4.1".
  - Read-only test access "restores legitimate performance while preventing test modification attempts" (§5.2).
  - More submissions raised both the pass rate (80% → 83%) and cheating (33% → 38%) (§5.3).
  - LLM monitors caught only "42-50%" of cheats on the SWE-bench variant (§6).
- Models treat system prompts as no more privileged than other text unless trained to ([Instruction Hierarchy](https://arxiv.org/abs/2404.13208), GPT-3.5; adversarial setting).

### 7. Workflow patterns that help, and when

- **Anthropic's conditions per pattern** ([Building effective agents](https://www.anthropic.com/research/building-effective-agents), 2024-12-19; the page now notes its tooling landscape "has changed"):
  - "finding the simplest solution possible, and only increasing complexity when needed"
  - "consider adding complexity *only* when it demonstrably improves outcomes"
  - Chaining: when the task "can be easily and cleanly decomposed into fixed subtasks".
  - Routing: "distinct categories … and where classification can be handled accurately".
  - Orchestrator-workers: "complex tasks where you can't predict the subtasks needed (in coding, for example, the number of files that need to be changed…)".
  - Evaluator-optimizer: "clear evaluation criteria, and when iterative refinement provides measurable value".
  - Agents need "'ground truth' from the environment at each step".
- **Multi-agent pays for breadth, not for sequential coding.**
  - Anthropic's research system beat single-agent Opus 4 by 90.2% on breadth-first research, but "multi-agent systems use about 15× more tokens than chats", and "most coding tasks involve fewer truly parallelizable tasks than research" ([multi-agent research system](https://www.anthropic.com/engineering/multi-agent-research-system), 2025-06-13). Its prompting "focuses on instilling good heuristics rather than rigid rules".
  - [Kim et al.](https://arxiv.org/abs/2512.08296) (preprint 2025): results range from "+80.8% on decomposable financial reasoning to -70.0% on sequential planning". By benchmark: "PlanCraft exhibits consistent degradation across all MAS variants (from -70% to -39%)", and "SWE-bench Verified shows slight degradation across all MAS architectures (from -15% to -2%)". Tasks where a single agent already exceeds 45% "experience negative returns". Overhead is "1.6–6.2× token budgets". Error amplification is 17.2× for independent agents.
  - Cognition, the makers of Devin: "running multiple agents in collaboration only results in fragile systems" ([Don't Build Multi-Agents](https://cognition.ai/blog/dont-build-multi-agents), 2025-06-12; maintainer opinion, no measurements).
  - [MAST](https://arxiv.org/abs/2503.13657) (2025): 41–86.7% failure rates in seven open-source multi-agent frameworks; "many existing verifiers perform only superficial checks, despite being prompted to perform thorough verification".
- **Subagents.** "Handing the same task to a subagent doesn't make the answer any better"; "a fresh subagent first has to gather context your conversation already had, so it can end up *slower*" ([Claude Code best practices](https://code.claude.com/docs/en/best-practices)).
- **Searched workflows beat hand-designed ones.** AFlow reports "5.7% average improvement over state-of-the-art baselines" ([AFlow](https://arxiv.org/abs/2410.10762)), and ADAS finds agents that "greatly outperform state-of-the-art hand-designed agents" ([ADAS](https://arxiv.org/abs/2408.08435)). Both use non-agentic benchmarks of the GPT-4o era. [INFERENCE] A procedure should be measured before it is kept.

### 8. What is unknown, model-specific or contradictory

- **No direct test of the question.** No study compares a long plan → harden → execute → review skill against short rules plus autonomy on frontier coding agents. The closest are Liu et al. (a 4-phase plan, mid-tier models) and SkillsBench (domain skills on terminal tasks, not open-ended coding with review).
- **Defect rate is unmeasured.** Gloaguen et al. and Lulla et al. list code quality and security as future work, and SkillsBench uses pass/fail verifiers. Field studies of AI review measure comments addressed, not defects caught.
- **Model drift.** Advice reverses across generations:
  - GPT-4.1 gained +4% from "inducing explicit planning", against GPT-5-Codex, for which the planning section is "no longer needed".
  - Self-check prompts are recommended in general, against "remove these instructions" on Opus 5.
  - Emphasis that older models needed now overshoots: "Claude Opus 4.5 and Claude Opus 4.6 are also more responsive to the system prompt than previous models … these models might now overtrigger. The fix is to soften any aggressive language" ([Prompting best practices](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/claude-prompting-best-practices)).
  - Context as "a finite resource" (Anthropic, 2025-09) vs "The context window is your main constraint, manage it aggressively", now listed by Anthropic under "What you can stop doing".
  - Most self-correction, planning and multi-agent studies use GPT-3.5/4/4o-era models.
- **Rules are not neutral filler on literal followers.** GPT-5 "expends reasoning tokens searching for a way to reconcile the contradictions" ([GPT-5 guide](https://cookbook.openai.com/examples/gpt-5/gpt-5_prompting_guide)). Fable 5.2 "treats an instruction that contains 'never' as absolute" and follows style rules "closely" ([Fable 5.2](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/prompting-claude-fable-5-2)).
  - Single lines move behaviour and cost a lot. In Anthropic's internal tests, a "finish the work" block halved unfinished sessions with "Output tokens rose by about 30 percent". An ownership sentence moved duplicate-code consolidation from "under 10 percent" to "about 75 percent" of runs, with "output tokens rose by about 70 to 80 percent".
  - These are internal and not reproducible.
- **Length effects are mixed.** Gloaguen et al. find no length effect on context files that average 641 words. SkillsBench finds comprehensive skills worst. The 200-line and 500-line targets are vendor heuristics with no published data. No study varies the size of an always-loaded rule brief.
- **Cost results conflict.** Gloaguen et al. report +20% cost; Lulla et al. report −28.64% runtime with total tokens unchanged.
- **Benchmarks are contaminated.** OpenAI stopped reporting SWE-bench Verified: "at least 59.4% of the audited problems have flawed test cases", and every frontier model tested "w[as] able to reproduce the original, human-written bug fix" ([OpenAI, 2026-02-23](https://openai.com/index/why-we-no-longer-evaluate-swe-bench-verified)). Results on SWE-bench Verified or Lite (Agentless, the GPT-4.1 figures, Gloaguen's Lite arm, part of Liu et al.) are weakened accordingly.
- **Per-task harm is invisible at normal sample sizes.** At three trials per condition, losses under ~24–30 points are undetectable (Zhang & Long).
- **Harness dependence.** The same model scores differently with skills depending on the harness: Opus 4.7 gets 61.2% in Claude Code and 53.1% in OpenHands (SkillsBench). Nothing here was measured on omp.

### Verification

Run on 2026-12-06, read-only, with no credentials:
- **arXiv citations:** all 52 arXiv IDs cited here were queried through the arXiv export API. Each resolves, and its returned title matches the cited title.
- **Other cited URLs:** every non-arXiv source in Used was requested over HTTP and returned 200. Rejected leads were not required to resolve.
- **Repository sizes:** the mapping table's lines, words, bytes, `<rule>` blocks and "never" counts come from `wc` and `grep` on this worktree.
- **Figures re-read from the full text after review:**
  - Kim et al.: PlanCraft −70 to −39%, SWE-bench Verified −15 to −2%.
  - SkillsBench: Table 9 buckets and n = 5, and the 4.8 KB median.
  - Liu et al.: Finding 7 and its contamination caveat.
  - The Nandi et al. and PAUSE abstracts.
  - An independent reviewer spot-checked about 15 further quotes and numbers against the fetched pages and found every one present.

Every other quote rests on a single fetch, recorded in the research notes. Vendor-internal numbers (Anthropic's Fable 5.2 measurements, OpenAI's internal evals) cannot be reproduced and are **unverified**. No experiment on Overlord's own skills was run.

---

## Mapping to Overlord's skills and worker brief

Sizes measured in this worktree on 2026-12-06 with `wc` (see Verification). Token figures are estimates at about 1.3 tokens per word. [INFERENCE] throughout: no source tested these files.

| Artifact | Size | What the evidence supports | What the evidence argues against | Not addressed |
|---|---|---|---|---|
| `worker.md` (always loaded) | 189 lines, 2,238 words (~2.9k tokens), 23 `<rule>` blocks, 28 "never" | Size sits at Anthropic's ~200-line ceiling (§5). The directive count is plausibly inside IFScale's near-ceiling range for simple rules (§1). Rules that the merge guard, `run_process` and strikes already enforce follow the hook/deny pattern Anthropic recommends (§6). The `QUESTION:`/`BLOCKED:` routes are escape hatches of the kind that cut test cheating for GPT-5 and o3 in ImpossibleBench (§6). | Absolute wording: Fable 5.2 treats "never" as absolute, and "ABSOLUTE RULE" is the kind of emphasis Anthropic says causes over-application. Restating in prose what a tool already refuses costs attention on every task and adds no enforcement (Gloaguen: instructions get followed and add steps). Each new rule should fix an observed failure (Codex: "add new rules only after you notice repeated mistakes"). | The right directive count for behavioural (not keyword) rules; where omp places the brief relative to the task. |
| `do` (router) | 124 lines, 1,334 words | Routing fits when categories are distinct and classification is accurate (§7). The `direct` route matches "simplest solution possible". | Nothing directly. A router that sends work to heavy pipelines inherits their costs. | Router accuracy has never been measured on Overlord tickets. |
| `feature` (plan → harden → implement → PR → review → fix → merge) | 88 lines, 831 words; loads `write-plan`, `harden-plan`, `execute-plan` and a review skill, about 5.5k words (~7k tokens) of procedure before review | An independent review in a fresh context helps (§3). Merging only through a gate is tool enforcement (§6). A written spec for an unclear task matches Anthropic's SPEC.md advice. Its "fix it, or … record why" rule already allows rejecting a wrong finding. | A mandatory plan plus hardening for every feature: same-model planning ≈ no plan (PAUSE), extra phases can hurt (Liu et al.), and both vendors make planning conditional (§2). Answering every finding still spends effort on a low-precision signal ("A reviewer … will always find *something*"; AI review F1 19%) (§3). The stacked procedure is pipeline guidance, the kind SkillsBench's harmful cases share (§5). | Whether harden-plan's code-grounded checks behave like a sound verifier. No source measures LLM-reads-code plan review. |
| `write-plan` | 204 lines, 1,336 words | A short, high-level plan helps when it matches the model's strategy (§2). Self-planning research found steps should be "concise and at a high level" ([Jiang et al., TOSEM](https://arxiv.org/abs/2303.06689)). | Bite-sized, file-by-file plans written for a "fresh implementer" are the detailed end; Anthropic says "Prefer general instructions over prescriptive steps". | Plan granularity for a frontier executor. |
| `harden-plan` | 145 lines, 2,681 words (16.7 KB); loops "until a round produces no fixes" (critical and major findings only), with an exit after 3 rounds of critical findings | Checking a plan's claims against the code and docs is closer to external verification than self-critique (§2). | A loop that ends only on a clean round asks an LLM critic, which always finds something, to converge. CodeMonkeys finds loops get "stuck" once the model approves its own work (§3). Its size is 3.5× the median SKILL.md in SkillsBench's sample (§5). | Its measured effect on defects or success. |
| `execute-plan` | 91 lines, 678 words; default is one fresh sub-agent per task; "Never skip a verification" | Fresh context per task limits context rot (§1). Running each task's checks is verification with new information (§6). | Subagents bring "not a smarter answer" and can be "*slower*". Multi-agent setups lost 2–15% on SWE-bench Verified (Kim et al.). Coordination costs 1.4–6.2× the tokens (§7). | Whether per-task isolation pays on Overlord's long plans. |
| `bugfix` (reproduce → failing test → fix → PR → review) | 109 lines, 1,209 words | Strongly supported: a failing test is the external signal every self-correction study says works (§3, §6). | Liu et al. Finding 7: a mandated reproduction can trap a model when its reproduction test is wrong (the authors flag possible contamination). The procedure stops after three failed fixes, but it offers no lighter path for that case. | Defect-escape rates. |
| `debug-systematically` | 229 lines, 1,672 words, "Iron Law", red-flag and rationalization tables, repeated all-caps imperatives (STOP, MUST, ALWAYS, NO FIXES) | Root cause first with a reproducing test is execution-grounded (§3, §6). | Emphatic and absolute framing is what current vendor docs say causes over-application on Opus 4.5/4.6 and Fable 5.2 (§8). | Whether its anti-rationalization tables change behaviour on frontier models. |
| `campaign` | 408 lines, 4,100 words (25.2 KB, ~5.3–6.3k tokens) | Parallel work on features in unrelated parts of the code is the parallelizable case where multi-agent helps (§7). | It is the longest skill. Under Claude Code's compaction rule, which keeps the first 5,000 tokens, its tail would likely be cut; omp was not checked. Coordination overhead multiplies tokens (§7). | Any measurement of stacked-PR campaigns. |
| `sanitize` | 331 lines, 3,539 words (22.4 KB) | Its gates (format, lint, types, tests) are deterministic checks, the strongest lever (§6). | Length: the procedure around the gates is the costly part. | The value of the non-gate stages. |
| `brainstorm-design` | 294 lines, 2,588 words (17.0 KB); `<HARD-GATE>` approval block | Settling an ambiguous requirement before coding matches Anthropic's interview-to-spec advice and the Codex "plan when ambiguous" guidance (§2). | Length, and repeated all-caps imperatives (Do NOT, STOP, MUST) (§5, §8). | Whether the gate pays for itself on small changes. |
| `research` | 173 lines, 1,374 words | Parallel sub-agents fit breadth-first research (+90.2%, Anthropic §7). Citation checking is verification against sources. | Nothing directly. | Not a coding task; out of scope for most of the evidence. |

**What a trim looks like, if the owner chooses one.** [INFERENCE]
1. **Keep the verification core** of each skill: gates, failing tests, citation checks, and one fresh-context review scoped to correctness and to the stated root cause or plan.
2. **Make planning and hardening conditional** inside `feature`: plan when the work is multi-step or ambiguous, skip it for small, clear changes. Cap `harden-plan` at a fixed number of rounds, and answer review findings with a short rebuttal where they don't hold.
3. **Rewrite long skills toward compact form.** State the goal, the check that proves it, the applicability boundary and a light fallback. Cut narrated rationale and rationalization tables. Put the essential lines first.
4. **In `worker.md`, replace absolute wording with scoped rules and their reasons**, as Fable 5.2's guide advises. Drop prose that only repeats what a guard refuses. Hold the line count at or below today's.
5. **Measure each change on Overlord's own tickets**, paired with and without it, with enough trials. The [queen-prompt-optimisation report](queen-prompt-optimisation.md) already shows small eval sets cannot separate a 7–10 pp effect from noise.

---

## Refused

- **The effect of multi-stage procedural skills (plan → harden → execute → review) versus short rules on task success, speed or cost for 2025–2026 frontier coding agents.**
  - Searched: arXiv 2025–2026 (planning in SWE-agents, agent skills, SOPs, context files), Anthropic and OpenAI engineering posts and docs, the SWE-bench maintainers' pages.
  - Found: adjacent studies only (Liu et al., PAUSE, SkillsBench, Nandi et al.), none of which tests this design.
  - Next: a paired evaluation on Overlord's own ticket history.
- **Defect rate under either approach.**
  - Searched: the same sources, plus AI code review studies.
  - Found: success and cost metrics, comments addressed (Sun et al.) and benchmark F1 (SWR-Bench). No defect-escape measurement with versus without a review stage or a pipeline.
- **A measured curve of adherence against the size of an always-loaded brief, for behavioural rules.**
  - Found: keyword and formatting instruction studies (IFScale, ManyIFEval), plus vendor heuristics without data ("under 200 lines", "reduce adherence").
- **Few-shot examples versus a written procedure for steering a coding agent.**
  - Found: classification-era studies and vendor guidance only.
- **Google / Gemini primary prompting guidance.** Not fetched in this pass. Gemini appears only as a model inside the studies cited.
- **"Curse of Instructions" (OpenReview R6q67CDBCH).** The page returned a browser check and could not be read, so it is not cited.

## Assumptions

- **"Late 2026 coding agents"** means frontier reasoning models (Claude Opus/Sonnet 5.x, Fable 5.2, GPT-5.x/Codex, Gemini 3.x) in a tool-using harness. This rules out conclusions drawn only from non-reasoning 2023–2024 models, which are cited for direction, never magnitude.
- **Overlord's harness is omp, not Claude Code.** Claude Code-specific mechanics (the compaction budget for skills, hooks, the skill listing budget) are cited as the vendor's design rationale. How omp handles them was not checked.
- **"Defect rate"** means bugs that survive into merged code. No source measures this, so the question's defect-rate part is refused rather than proxied.
- **The decision is about the design of Overlord's skills and brief, not about Overlord's merge guard or tooling.** Tool enforcement is treated as given.
- **Vendor documentation describes vendor-recommended practice for current models.** Its internal numbers are reported as stated and marked unreproducible.

---

## Sources

### Used

Peer-reviewed papers (venue as stated on the fetched page)
- [Harada et al., When Instructions Multiply](https://arxiv.org/abs/2509.21051), Findings of EMNLP 2025, arXiv v1 2025-09-25. Supports: adherence falls with instruction count; on code, tests pass while style instructions drop.
- [Liu et al., Lost in the Middle](https://arxiv.org/abs/2307.03172), TACL. Supports: position effects (2023 models).
- [Huang et al., LLMs Cannot Self-Correct Reasoning Yet](https://arxiv.org/abs/2310.01798), ICLR 2024. Supports: intrinsic self-correction degrades accuracy.
- [Kamoi et al., When Can LLMs Actually Correct Their Own Mistakes?](https://arxiv.org/abs/2406.01297), TACL 2024. Supports: self-correction works with reliable external feedback.
- [Gou et al., CRITIC](https://arxiv.org/abs/2305.11738), ICLR 2024. Supports: tool feedback drives the gain.
- [Olausson et al., Is Self-Repair a Silver Bullet?](https://arxiv.org/abs/2306.09896), ICLR 2024. Supports: feedback quality is the bottleneck; stronger and human feedback help.
- [Zhong et al., ImpossibleBench](https://arxiv.org/abs/2510.20270), ICLR 2026 (arXiv v1 2025-10-23). Supports: test cheating; prompt vs read-only tests; monitor sensitivity.
- [Liu et al., From Plan to Action](https://arxiv.org/abs/2604.12147), ASE '26 per header, v3 2026-08-07. Supports: plan effects on SWE-agents.
- [Jiang et al., Self-planning Code Generation](https://arxiv.org/abs/2303.06689), TOSEM per header. Supports: concise high-level plans (code-davinci-002).

arXiv preprints
- [Jaroslawicz et al., IFScale](https://arxiv.org/html/2507.11538), v1 2025-07-15. Supports: instruction-density curves for 2025 models; latency.
- [Levy et al., Same Task, More Tokens](https://arxiv.org/abs/2402.14848), 2024. Supports: degradation at ~3k tokens.
- [Modarressi et al., NoLiMa](https://arxiv.org/abs/2502.05167), 2025. [Hsieh et al., RULER](https://arxiv.org/abs/2404.06654), 2024. Support: usable context below the advertised window.
- [Jiang et al., FollowBench](https://arxiv.org/abs/2310.20410), 2023. [Wen et al., ComplexBench](https://arxiv.org/abs/2407.03978), v3 2024-10-31. [Zeng et al., Order Matters](https://arxiv.org/abs/2502.17204), v2 2025-03. Support: multi-constraint weaknesses and order effects.
- [Gloaguen et al., Evaluating AGENTS.md](https://arxiv.org/abs/2602.11988), v3 2026-09-29. Supports: context files followed, +20% cost, no success gain.
- [Lulla et al., AGENTS.md efficiency](https://arxiv.org/abs/2601.20404), v2 2026-03-30. Supports: runtime and output-token reduction on Codex (conflicting).
- [Khatri, Do Context Files Help Coding Agents?](https://arxiv.org/abs/2607.27250), v1 2026-07-28. Supports: no correctness effect within 10–15 pp.
- [Xia et al., Agentless](https://arxiv.org/abs/2407.01489), v2 2024-10-29. Supports: simple pipeline baseline; reproduction-test ablation.
- [Patel et al., PAUSE](https://arxiv.org/abs/2610.29870), 2026-10-21. Supports: self-planning ≈ no plan; stronger external planner helps.
- [Liu et al., LivePlan](https://arxiv.org/abs/2608.06701), 2026-08-07. Supports: event-triggered advice at low cost.
- [Kambhampati et al., LLM-Modulo](https://arxiv.org/abs/2402.01817), 2024. [Stechly et al., Self-Verification Limitations](https://arxiv.org/abs/2402.08115), 2024. [Valmeekam et al., LLMs Still Can't Plan; Can LRMs?](https://arxiv.org/abs/2409.13373), 2024. Support: plan self-review vs sound verification.
- [Kapoor et al., AI Agents That Matter](https://arxiv.org/abs/2407.01502), 2024. Supports: simple baselines match complex agents at lower cost.
- [Chen et al., Self-Debugging](https://arxiv.org/abs/2304.05128), v2 2023-10-05. [Shinn et al., Reflexion](https://arxiv.org/abs/2303.11366), 2023. [Madaan et al., Self-Refine](https://arxiv.org/abs/2303.17651), 2023. Support: test signals drive self-repair gains.
- [Panickssery et al.](https://arxiv.org/abs/2404.13076), 2024. [Xu et al., Pride and Prejudice](https://arxiv.org/abs/2402.11436), 2024. Support: self-preference bias.
- [Weatherhead et al., Illusions of reflection](https://arxiv.org/abs/2510.18254), v2 2025-10-23. Supports: reflection repeats violations on 2025 reasoning models.
- [Kumar et al., SCoRe](https://arxiv.org/abs/2409.12917), v2 2024-10-04. Supports: self-correction can be trained, not prompted.
- [Ehrlich et al., CodeMonkeys](https://arxiv.org/abs/2501.14723), v2 2025-02-03. Supports: stuck loops; fresh starts; executable scripts.
- [Sun et al., Does AI Code Review Lead to Code Changes?](https://arxiv.org/abs/2508.18771), v2 2026-04-25. [Zeng et al., SWR-Bench](https://arxiv.org/abs/2509.01494), v2 2026-06-05. Support: low precision of AI review.
- [Mathews & Nagappan, TDD for Code Generation](https://arxiv.org/abs/2402.13521), v2 2024-06-11. [Chen et al., CodeT](https://arxiv.org/abs/2207.10397), v2 2022-11-23. Support: tests raise solve rates.
- [Wallace et al., The Instruction Hierarchy](https://arxiv.org/abs/2404.13208), 2024. Supports: prose has no guaranteed priority.
- [Li et al., SkillsBench](https://arxiv.org/abs/2602.12670v4), v4 2026-06-14. [Zhang & Long, SkillsBench audit](https://arxiv.org/abs/2611.33943), 2026-11-25. [Liu et al., Agentic skills in the wild](https://arxiv.org/abs/2604.04323), 2026-04-06. [Xu et al., Skill distillation](https://arxiv.org/abs/2604.01608), 2026-04-02. Support: skill effects, size, harm detection.
- [Nandi et al., Agent Architecture Cost-Success Trade-offs](https://arxiv.org/abs/2611.12953), 2026-11-07. Supports: token and latency multipliers of coordinated designs.
- [Kim et al., Towards a Science of Scaling Agent Systems](https://arxiv.org/abs/2512.08296), v1 2025-12-09. Supports: multi-agent gains and losses by task structure.
- [Cemri et al., Why Do Multi-Agent LLM Systems Fail?](https://arxiv.org/abs/2503.13657), 2025. Supports: failure taxonomy; superficial verifiers.
- [Wang et al., Rethinking the Bounds of LLM Reasoning](https://arxiv.org/abs/2402.18272), 2024. Supports: a single prompt with demonstrations ≈ multi-agent discussion.
- [Zhang et al., AFlow](https://arxiv.org/abs/2410.10762), 2024. [Hu et al., ADAS](https://arxiv.org/abs/2408.08435), 2024. Support: searched workflows beat hand-designed ones.
- [Min et al., Rethinking the Role of Demonstrations](https://arxiv.org/abs/2202.12837), v2 2022. [Nori et al., From Medprompt to o1](https://arxiv.org/abs/2411.03590), 2024. [DeepSeek-AI, DeepSeek-R1](https://arxiv.org/html/2501.12948v1), v1 2025-01. Support: what examples steer; few-shot on reasoning models.

Vendor documentation and engineering posts (undated docs fetched 2026-12-06)
- Anthropic: [Claude Code best practices](https://code.claude.com/docs/en/best-practices); [Memory](https://code.claude.com/docs/en/memory); [Skills](https://code.claude.com/docs/en/skills); [Hooks guide](https://code.claude.com/docs/en/hooks-guide); [Common workflows](https://code.claude.com/docs/en/common-workflows.md); [Skill authoring best practices](https://platform.claude.com/docs/en/agents-and-tools/agent-skills/best-practices); [Prompting best practices](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/claude-prompting-best-practices); [Prompting Claude Fable 5.2](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/prompting-claude-fable-5-2); [Building effective agents](https://www.anthropic.com/research/building-effective-agents) (2024-12-19); [Multi-agent research system](https://www.anthropic.com/engineering/multi-agent-research-system) (2025-06-13); [Effective context engineering](https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents) (2025-09-29); [Agent Skills](https://www.anthropic.com/engineering/equipping-agents-for-the-real-world-with-agent-skills) (2025-10-16); [Effective harnesses for long-running agents](https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents) (2025-11-26).
- OpenAI: [GPT-5-Codex prompting guide, pinned notebook](https://raw.githubusercontent.com/openai/openai-cookbook/499c4c8719bbae2394f856a87647d56d4afe8b06/examples/gpt-5-codex_prompting_guide.ipynb) (2025-09-23); [Codex Prompting Guide](https://cookbook.openai.com/examples/gpt-5/codex_prompting_guide) (2026-02-25); [GPT-5 prompting guide](https://cookbook.openai.com/examples/gpt-5/gpt-5_prompting_guide) (archived); [GPT-4.1 prompting guide](https://cookbook.openai.com/examples/gpt4-1_prompting_guide) (archived); [Reasoning best practices](https://platform.openai.com/docs/guides/reasoning-best-practices); [Codex best practices](https://developers.openai.com/codex/learn/best-practices); [Introducing Codex](https://openai.com/index/introducing-codex/) (2025); [Introducing SWE-bench Verified](https://openai.com/index/introducing-swe-bench-verified/); [Why we no longer evaluate SWE-bench Verified](https://openai.com/index/why-we-no-longer-evaluate-swe-bench-verified) (2026-02-23).
- Benchmark and project maintainers: [SWE-bench Verified](https://www.swebench.com/verified.html); [mini-swe-agent README](https://github.com/SWE-agent/mini-swe-agent); [Cognition, Don't Build Multi-Agents](https://cognition.ai/blog/dont-build-multi-agents) (2025-06-12, opinion).
- Industry report: [Chroma, Context Rot](https://research.trychroma.com/context-rot) (2025-07-14).

Repository files measured (this worktree, 2026-12-06): `crates/overlord/templates/worker.md`; `skills/{do,feature,bugfix,campaign,write-plan,harden-plan,execute-plan,research,sanitize,debug-systematically,brainstorm-design}/SKILL.md`.

### Rejected
- https://openreview.net/forum?id=R6q67CDBCH ("Curse of Instructions"): primary source, but the fetch returned a browser check.
- https://grimoire.artificerdigital.com/scouts/2026-06-29-agents-md-efficacy-context-files, https://www.merci-news.com/en/blog/do-agents-md-files-help-coding-agents-2026, https://groundy.com/articles/do-agents-md-files-actually-help-coding-agents-a-new-benchmark-tests/, https://www.infoq.com/news/2026/03/agents-context-file-value-review: blog or news summaries of the AGENTS.md studies; the papers were read instead.
- https://github.com/Orvii/context-file-evidence: third-party notes repository.
- https://thegrigorian.medium.com/how-far-can-you-push-before-they-break-instruction-saturation-in-llms-493421af65e5, https://blog.cani.ne.jp/garden/do-llms-understand-for-each.html: personal blogs.
- https://cookbook.openai.com/examples/gpt-5-codex_prompting_guide: returns 404; the same guide was read at a pinned GitHub commit.
- Mirrors and summaries of the GPT-5-Codex guide (adam.holter.com, zenn.dev, qiita.com, runalph.ai): secondary.
- Commentary on SWE-bench Verified's retirement (Epoch AI, latent.space, decrypt, the-decoder and others): secondary; OpenAI's post was read instead.
- OpenAI "Separating signal from noise in coding evaluations": the fetch failed; a blog snippet's claim that OpenAI retracted its SWE-bench Pro recommendation stays unverified and is not used.
- https://www.oreilly.com/radar/long-running-agents, https://nicolasbustamante.com/blog/long-running-agent-engineering: secondary or personal blogs.
- https://www.alphaxiv.org/abs/2608.06701, https://www.alphaxiv.org/abs/2510.20270, https://huggingface.co/papers/2510.20270, https://canagentswork.com/benchmarks/impossiblebench/: AI summaries or aggregators; arXiv was read instead.
- Google Research and MIT Media Lab summaries of Kim et al., including a Nature Machine Intelligence version: institutional summaries, not fetched as the paper; arXiv was used.
- https://www.swebench.com/bash-only.html: 404; the Verified page was used.
- Search hits not fetched, therefore not cited: arXiv 2511.12884, 2510.21413, 2511.05931, 2512.10218, 2610.21073, 2607.09691, 2603.28119, 2505.16339, 2508.11034, 2507.19115, 2509.14856, 2512.00729, 2506.21285, 2505.13445; ChatDev (2307.07924), AutoCodeRover (2404.05427), CodeAct (2402.01030), ReAct (2210.03629); the OpenAI PLANS.md cookbook (archived).
