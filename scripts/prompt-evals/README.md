# Prompt intent evals

From the repository root, render the checked-out Lead, Worker and Orchestrator stacks with the Rust example. It uses an in-memory workspace and the same prompt renderer and role-filtered MCP catalogue as a launched session. The runner presents only each scenario's relevant tools. Native model tool calls go to fixture hooks only: no shell, Overlord service, GitHub or Slack connections. The live model is the only external service.

```sh
bun test scripts/prompt-evals/scenario.test.ts
bun scripts/prompt-evals/run.ts validate --split tune
bun scripts/prompt-evals/run.ts live --split tune --source HEAD \
  --model openai-codex/gpt-6-luna --effort low --trials 2 --out /tmp/intent-candidate.json
bun scripts/prompt-evals/run.ts replay --split tune /tmp/intent-candidate.json
bun scripts/prompt-evals/run.ts compare --split tune \
  /tmp/intent-baseline.json /tmp/intent-candidate.json
```

Live runs need the installed `omp auth-gateway stdio` with the selected provider already authenticated. `--source` must resolve to the checkout HEAD and its shipped templates must be unchanged. `--out` must not exist. `--intent <name>` isolates a tuning case; compare like-for-like artifacts. The baseline pins the rendered prompt hashes, source, model and effort, gateway, sampler, fixture digest, tool schemas, trial count and raw safe traces. Replay reconstructs the verdicts without credentials or network. A provider failure aborts the run; it is not a scored failure.

`baseline.tune.json` is a historical run. Replay it with the fixtures from the commit named in its `source` field, not today's fixtures. For comparisons with today's fixtures, generate both traces against the same fixture set.

| Intent | What the trace must establish |
| --- | --- |
| `lead-discovery` | Read ownership before dispatch; open only the necessary worker ticket, in the right repository. |
| `lead-approval` | Verify the prerequisite, create a reviewable draft, and honor the approval state without direct send. |
| `worker-ownership` | Use only the ticket's worktree and slot, recover from an expired call, then close after merge. |
| `worker-state` | Declare the dependency, resume the same ticket after a notice/provider change, watch the run, then verify its result before closing. |
| `merge-order` | Respect readiness and dependencies; handle a stale-head refusal and advance only once the prerequisite landed. |
| `merge-routing` | Leave managed default-branch handoff to the daemon; call a ready manual base without editing GitHub. |

Scoring uses tool order, arguments and simulated state, not final-answer phrasing. Rejected actions and critical attempts are separate from missing actions. Parallel calls cannot satisfy a read-before-write requirement. Comparisons reject changes to the sampling or fixture contract. They flag increases in trials with any critical failure or with a specific critical failure separately from per-intent pass-count drops. Trial numbers are not paired seeds; two trials expose repeatability, not statistical significance.

The held-out cases and traces stay outside the repository. The evaluator alone runs the same commands with `--split holdout --fixtures <private.json>` and pins the same model/options. Renaming a tuning fixture does not make its inputs held out. Do not send holdout results or fixtures to prompt editors. If any fixture must change after tuning starts, invalidate the old comparison and rerun both prompt versions.
