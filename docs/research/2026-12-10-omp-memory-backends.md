# Which omp memory backend should Overlord's sessions use?

Question: omp 19.4.11 can give each session a long-term memory (`memory.backend`). Which backend is best for
Overlord's sessions, and how should it be configured?

## Answer

**Keep omp's `memory.backend` at `off` (its default) for Overlord's sessions.** None of the backends we ran
(mnemopi, hindsight) improves on what Overlord already gives every session; `local` and sharpshooter were read, not
run. Here is why:

- **mnemopi isolates every worktree** (verified), and sharpshooter is documented to do the same (read). Both key
  memory on the session's working directory. Overlord gives every ticket a new worktree, so each ticket would start
  with an empty memory and nothing would carry over between tickets. Verified: a fact retained in the git repository
  `proj-a` was not found from its `git worktree` `proj-a-wt1` under `per-project` or `per-project-tagged`
  (Findings §3).
- **Overlord already recalls workspace memory into every dispatch**, from its own curated records (tickets, notes,
  pins). A re-implementation of the algorithm Overlord documents ranked better on our fact set than mnemopi (hit@8
  0.90 against 0.675; Findings §2). omp's backends add a second memory built from raw transcripts. With retention
  after every turn, transcript chunks were recalled ahead of the fact itself (Findings §4).
- **hindsight is the only backend that fits Overlord's layout.** It folds every git worktree of one repository into
  one project tag (verified). Its outbox also survived a server outage (verified). It costs an LLM extraction on
  every retain: about 2,100 input tokens for a one-sentence fact. Its default auto-retain also re-sends the whole
  session transcript every 3 turns. Use it only if the user wants a second, transcript-based memory. The settings are in
  [How to configure](#how-to-configure-hindsight-if-wanted).

**Where the settings go.** The file the ticket names, `~/.local/share/overlord/omp/config.yml`, is the wrong place.
overlordd rewrites that overlay from a constant on every session launch (`write_if_changed(&overlay, OVERLAY…)`,
[`crates/overlord/src/omp.rs:67,478`](../../crates/overlord/src/omp.rs)), so a hand edit there is lost. Put
per-machine settings in omp's own `config.yml` in Overlord's agent dir, `~/.local/share/overlord/agent/config.yml`
(the agent dir is `PI_CODING_AGENT_DIR`, `omp.rs:5-8`). To make a backend the default on every install, change
`OVERLAY` in a pull request.

Three small omp-side changes would make mnemopi viable for Overlord. They are proposed to the main session
([Proposed omp changes](#proposed-omp-changes)).

## Findings

Version under study: omp 19.4.11 (`/opt/homebrew/Cellar/omp/19.4.11`) and `@oh-my-pi/pi-mnemopi` 19.4.11 from npm.
Overlord code is read at `main` as of 2026-12-10. "Verified" means run on 2026-12-10, on this Mac (M-series, 14 cores,
48 GB, shared, load average 15 to 44 during the runs). Every run used a throwaway `HOME`, `PI_CODING_AGENT_DIR` and
`OMP_DAEMON_DIR` under `/tmp/ompstudy`. The live `~/.omp`, Overlord's config and the live Hindsight bank were never
touched. Only synthetic facts were used, and no model call left the machine. The harness and the dataset are in
[`2026-12-10-omp-memory-backends/`](2026-12-10-omp-memory-backends/).

### 1. What the backends are

omp 19.4.11 has **five** values, not four: `off|local|hindsight|mnemopi|sharpshooter`
(`omp config list`: `memory.backend = off (off|local|hindsight|mnemopi|sharpshooter)`;
[omp://memory.md](omp://memory.md), table "memory.backend").

| Backend | Storage | What it remembers | Agent tools | Model calls | Scope key |
| --- | --- | --- | --- | --- | --- |
| `off` | none | nothing | none | none | n/a |
| `local` | files under the agent dir (`MEMORY.md`, `memory_summary.md`, `learned.md`, `skills/`) | per-session extraction, then cross-session consolidation, from persisted sessions idle ≥ 12 h (`memories.minRolloutIdleHours: 12`) | `learn` only; no `recall`/`retain`/`reflect` | phase 1 on the `default` role, once per session; phase 2 on `smol` ([memory.md](omp://memory.md) §"Model selection") | "project" [read, key not verified] |
| `hindsight` | a Hindsight server (Postgres) | transcripts retained every 3 user turns (`retainMode: full-session`), plus explicit `retain`; server-side fact extraction, observations, mental models | `recall`, `retain`, `reflect` | every retain and reflect runs the server's LLM; the agent's model is not used | bank, plus tag `project:<basename of the git primary checkout>` ([memory.md](omp://memory.md) §Hindsight) |
| `mnemopi` | local SQLite per bank under `<agentDir>/memories/mnemopi/` | transcripts every 4 user turns, plus explicit `retain`; FTS5, optional local embeddings, optional LLM fact extraction | `recall`, `retain`, `reflect` (local recall, no synthesis), `memory_edit` | `llmMode: smol` by default resolves the `memory` role (`tiny`, then `smol`); `none` disables them ([mnemosyne-memory-backend.md](omp://mnemosyne-memory-backend.md) §Settings) | basename + hash of the absolute cwd ([mnemosyne-memory-backend.md](omp://mnemosyne-memory-backend.md) §Scoping) |
| `sharpshooter` | three decision files per bank under `<agentDir>/memories/sharpshooter/<bank>/` | user decisions extracted from each prompt, consolidated every 5 min | none | the `smol` role, once per user prompt and per consolidation | "derived from the working directory" ([memory.md](omp://memory.md) §Sharpshooter) [read] |

Facts behind the table:

- **Hindsight needs an LLM to store anything.** Upstream: "Only the LLM needs setting up … Extracts facts on retain,
  consolidates observations, writes reflect answers and pages". The default model is `gpt-5-nano`, and the embedding
  model and the reranker run locally ([Hindsight docs, Models](https://hindsight.ai/oss/developer/models), docs
  v1.3, read 2026-12-10). It is MIT-licensed and ships as a Docker image with embedded Postgres (`pg0`) or runs against
  an external Postgres ([README](https://github.com/vectorize-io/hindsight), read 2026-12-10).
- **The Hindsight `reflect` tool synthesises on the server; the mnemopi `reflect` tool does not.** The omp docs say
  "Mnemopi `reflect` is local recall plus formatting. It does not implement the synthesis promised by the generic
  model-facing `reflect` prompt" ([omp://tools/reflect.md](omp://tools/reflect.md) §Notes).
- **omp's Hindsight backend expects a reachable server**, by default `http://localhost:8888`
  (`hindsight.apiUrl`). Overlord's existing Hindsight client reaches the user's own server through the `hindsight`
  entry of `<agent dir>/mcp.json`, one bank per workspace key, never the `personal` or `work` banks
  ([`crates/overlord/src/hindsight/bank.rs:1-10`](../../crates/overlord/src/hindsight/bank.rs)).

### 2. Retrieval quality and speed (mnemopi measured; Overlord's algorithm as a reference)

**Dataset** ([`dataset.json`](2026-12-10-omp-memory-backends/dataset.json)): 40 project facts, 25 distractors and
40 queries, each with one expected fact. 14 queries share words with their fact ("lexical"). 26 are paraphrases with
no content word in common ("paraphrase"). The facts are about a fictional project, so a model cannot answer from
pretraining.

**mnemopi** ([`bench-mnemopi.ts`](2026-12-10-omp-memory-backends/bench-mnemopi.ts)) calls the package directly. It
uses the call omp's `recall` tool makes, `recallEnhanced(query, limit, { includeFacts: true })`
([omp://tools/recall.md](omp://tools/recall.md) §Flow 3), with limit 8 (`mnemopi.recallLimit` default) and no LLM.

**Overlord-like reference** ([`bench-rrf.ts`](2026-12-10-omp-memory-backends/bench-rrf.ts)) re-implements the
algorithm Overlord's own local memory documents: FTS5 bm25 over OR-prefix tokens, plus cosine KNN with bge-small
(floor 0.5), fused by reciprocal rank fusion with k=60, without the reranker
([`crates/overlord/src/memory/mod.rs:1-6`](../../crates/overlord/src/memory/mod.rs);
[`query.rs`](../../crates/overlord/src/memory/query.rs) `match_expr` for the OR-prefix tokens;
[`recall.rs:25,124`](../../crates/overlord/src/memory/recall.rs) `MIN_COSINE = 0.5`). It is a stand-in written for
this study, not Overlord's code.

| Configuration (verified) | hit@1 | hit@3 | hit@8 | lexical hit@8 (n=14) | paraphrase hit@8 (n=26) | recall p50 | time to index 65 rows | added RSS |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| mnemopi FTS only (`noEmbeddings: true`) | 0.50 | 0.50 | 0.50 | 0.93 | 0.27 | 0.4 ms | 29 ms | 8 MB |
| mnemopi + bge-small-en-v1.5 (local) | 0.675 | 0.675 | 0.675 | 1.00 | 0.50 | 13.6 ms | 0.9 s (model cached) | 333 MB |
| mnemopi + bge-base-en-v1.5 (omp's default `embeddingVariant: en`) | 0.60 | 0.60 | 0.60 | 1.00 | 0.38 | 41 ms | 3.1 s (model cached) | 1,138 MB |
| mnemopi FTS + `polyphonicRecall` | 0.50 | 0.50 | 0.50 | 0.93 | 0.27 | 0.7 ms | 31 ms | 7 MB |
| mnemopi bge-small + `polyphonicRecall` | 0.65 | 0.675 | 0.675 | 1.00 | 0.50 | 13.7 ms | 0.9 s | 346 MB |
| Overlord-like reference (bm25 + bge-small, RRF, no rerank) | 0.70 | 0.875 | 0.90 | 1.00 | 0.85 | 13.5 ms | 1.35 s | 378 MB total |

What the numbers show:

- **mnemopi is precision-first by design.** It returns at most a few hits, often none (results per query:
  `4,2,1,3,1,1,3,1,2,1,3,1,1,1,0,2,0,0,0,1,…`), so hit@1 equals hit@8. A candidate is dropped unless it has enough
  lexical overlap or a dense similarity of at least 0.65:
  `if (lexical < minRel && candidate.signals.dense < 0.65) return null;`
  ([`pi-mnemopi/src/core/beam/recall.ts:822`](https://github.com/can1357/oh-my-pi/tree/main/packages/mnemopi), npm
  19.4.11). Paraphrases rarely reach 0.65, so embeddings recover only half of them.
- **omp's default embedding model did worse than the smaller one** on this set (0.60 against 0.675), and costs 3.4×
  the memory and 3× the latency.
- **Hindsight's recall quality was not measured.** Its extraction needs an LLM. Run locally with `gemma3:4b` on the
  loaded host, only 22 of the 65 items were retained after 14 min. Extraction calls timed out up to 300 s
  ("Ollama connection error after 4 attempts"), so the run was stopped rather than reported on half a bank. Upstream
  reports state-of-the-art LongMemEval results, independently reproduced
  ([README](https://github.com/vectorize-io/hindsight) §"Memory Performance & Accuracy"; vendor claim, **unverified**
  here). Recall latency was measured on the partial bank (about 22 documents, so a lower bound for a full bank): p50
  1.43 s, p95 1.8 s, max 2.3 s over the 40 queries (local embeddings and reranker, CPU, loaded host).
- **The sample is small.** With 40 queries, one query is 2.5 points, so treat differences under about 10 points as
  noise.

### 3. Scope and sharing across Overlord's sessions

**Overlord's layout.** Overlord runs many sessions at once, each ticket in its own worktree (this one:
`~/.herdr/worktrees/overlord/omp-memory-backend-study`). It launches them as
`omp --config <omp overlay> -e <extensions> --mode rpc-ui --no-ui [--model …] [--config <access overlay>]
[--append-system-prompt …] [--resume …]`, with no `--tools` restriction
([`crates/overlord/src/omp.rs:487-497`](../../crates/overlord/src/omp.rs),
[`crates/overlord/src/rpc/supervisor/child.rs:933-948`](../../crates/overlord/src/rpc/supervisor/child.rs)). All
sessions share one agent dir (`~/.local/share/overlord/agent`: in the last 7 days, 419 session files, 679 MB, 175 of
them over 1 MB). The per-workspace overlay only lists the allowed MCP servers
(`mcp: allowedServers: ["hindsight","exa","overlord"]`).

**Test.** In a throwaway agent dir, one fact was retained in repository `proj-a`, a global fact in repository
`proj-b` (`scope: "global"`), and then `recall` was run from `proj-a`, from its worktree `proj-a-wt1` and from `proj-b`
([`scen.sh`](2026-12-10-omp-memory-backends/scen.sh); a local fake OpenAI-compatible provider,
[`fake-provider.ts`](2026-12-10-omp-memory-backends/fake-provider.ts), scripts the tool calls).

| Backend / scoping (verified) | Banks created | proj-a fact seen from worktree `proj-a-wt1` | proj-a fact seen from other repo `proj-b` | global fact |
| --- | --- | --- | --- | --- |
| mnemopi `per-project` (default) | one per cwd: `proj-a-…`, `proj-a-wt1-…`, `proj-b-…` | **no** ("No relevant memories found.") | no | refused: "Mnemopi global scope requires global or per-project-tagged scoping." |
| mnemopi `per-project-tagged` | one per cwd, plus a shared bank | **no** (only the global fact) | no | stored, seen everywhere |
| mnemopi `global` | one shared bank | yes | **yes** (every repository mixed) | n/a |
| hindsight `per-project-tagged`, one `bankId` | one bank, tag `project:proj-a` | **yes**, and injected on the first model request | no ("No relevant memories found.") | needs `hindsight.globalScope: true` (read, not run) |

So for a worktree-per-ticket layout, only Hindsight's scope key (the git primary checkout) gives per-repository
memory shared by concurrent tickets. mnemopi's only sharing mode (`global`) mixes every repository and workspace. The
mnemopi docs state this choice: per-project uses "the current working directory alone … independent of the
surrounding git layout" ([mnemosyne-memory-backend.md](omp://mnemosyne-memory-backend.md) §Scoping). sharpshooter
also derives its bank from the working directory ([memory.md](omp://memory.md) §Sharpshooter; read, not run).

A per-workspace bank, such as `mnemopi.bank` or `hindsight.bankId` set to `overlord-<workspace>`, would need
Overlord to write it into the per-workspace overlay it already generates. **Unverified**: mnemopi's handling of
`mnemopi.bank` under `global` scoping was read in the docs, not run.

**Subagents** share the parent's memory state and run no automatic recall or retain of their own, for both backends
([omp://tools/retain.md](omp://tools/retain.md) §"Session scope"; read).

### 4. What gets injected, and how much

- **Hindsight**: the first-turn recall reached the model's **first** request (verified: the system prompt carried
  `- The Quillfeather deploy gate is named Foghorn … [world]`). The cap is `hindsight.recallMaxTokens: 1024`, plus a
  `<mental_models>` block of up to 16,000 characters when mental models are on (`mentalModelMaxRenderChars`;
  [omp://tools/retain.md](omp://tools/retain.md) §Notes).
- **mnemopi**: in our runs the `<memories>` block arrived from the **second** model request on, not the first
  (verified in rpc mode). In print mode it never arrived in a one-turn session. omp records the first-turn recall
  from an `agent_start` listener and refreshes the system prompt afterwards (binary,
  `maybeRecallOnAgentStart` → `refreshBaseSystemPrompt`). The cap is `mnemopi.injectionTokenLimit: 5000`.
- **Transcripts crowd out facts.** With `retainEveryNTurns: 1`, the second turn's `<memories>` block held 4 items.
  Three were transcript chunks: the session's own first question, an earlier question, and the earlier
  `STORE:` turn with its tool result. The explicitly retained fact came last. Automatic retention stores transcripts
  as `memoryType: "episode"` with `veracity: "unknown"`, weighted 0.8, above the `retain` tool's `veracity: "tool"`
  at 0.5 ([mnemosyne-memory-backend.md](omp://mnemosyne-memory-backend.md) §"Recall ranking weights").
  In Overlord, transcripts also carry every notice, brief and tool output the session saw.
- **`--tools` turns memory off.** A session started with a restricted `--tools` list has no memory backend (binary:
  `memoryEnabled: !restrictToolNames`; verified: "Mnemopi backend is not initialised for this session."). Overlord
  does not pass `--tools` today.

### 5. Cost, footprint and operations

| | mnemopi | hindsight | local | sharpshooter |
| --- | --- | --- | --- | --- |
| Model calls per session | none with `llmMode: none`; else the `memory` role for fact extraction | one server-side extraction per retain. **Verified**: a one-sentence item cost 2,099 input and 114 output tokens (gemma3:4b tokenizer, usage reported by the server). Auto-retain re-sends the **whole** session transcript under the session id every 3 turns (binary `retainSession`: `full-session` mode joins earlier transcript and new turns, `documentId = sessionId`) | phase 1 on the `default` role (the session's main model) for each session, phase 2 on `smol` | one `smol` call per user prompt ≥ 16 chars, one per consolidation |
| Machine footprint | **verified**: one shared `omp __omp_worker_mnemopi_embed` process, 1.31 GB RSS with the default model, kept 15 min after its last request; 445 MB of model and runtime download on first use (first session 10.6 s, the next 1.4 s) | **verified**: Docker image 6.56 GB; container 1.42 to 1.6 GiB RSS idle, with local embeddings and reranker | files only | files only |
| Server to run | none | a Hindsight server and its LLM credentials (one exists already: the `hindsight` MCP server) | none | none |
| What leaves the machine | nothing, unless `embeddingApiUrl`/`llmMode: remote` is set, or `llmMode: smol` resolves to a hosted model | full transcripts and retained facts go to the Hindsight server, then to its LLM provider | transcripts go to the `default`/`smol` model provider | prompts go to the `smol` model provider |
| Backup | **inference**: the mnemopi SQLite files live in the agent dir, which Overlord's backup copies whole ([`backup/snapshot.rs:174-193`](../../crates/overlord/src/backup/snapshot.rs)); a copy taken mid-write may not be consistent | server-side | in the agent dir | in the agent dir |

Secret handling: Hindsight outbox events and mnemopi writes are redacted for recognisable secrets before storage
([omp://tools/retain.md](omp://tools/retain.md) §Flow; read).

### 6. Failure behaviour

- **Hindsight, verified.** With the server stopped, a session still finished in 2.95 s, against 2.89 s with the server
  up. The `retain` tool answered "1 memory queued." and wrote
  `hindsight-outbox/<dest>/omp-retain-….json` (mode `0600`, tags `project:proj-a`). After a restart, the next session,
  started from the worktree, delivered it: the outbox was empty and the server listed the retain operation. The
  documented limits: 1,000 undelivered events per destination; quarantine after 7 days; refused requests (400, 413,
  422) quarantined; other failures retried with backoff from 5 s to 30 min
  ([omp://tools/retain.md](omp://tools/retain.md) §"Limits & Caps", §Errors). Automatic transcript retention does not
  use the outbox, so turns retained while the server is down are lost ([memory.md](omp://memory.md) §Hindsight). A
  failed first-turn recall is not retried in that session ([memory.md](omp://memory.md) §Hindsight). A hung server,
  as opposed to one refusing connections, would hold the first turn up to `recallTimeoutMs: 30000` (read, not run).
- **mnemopi, read.** Startup is best effort: if it fails, the session runs without memory and the tools say so
  ([mnemosyne-memory-backend.md](omp://mnemosyne-memory-backend.md) §"Operational notes"). Exit gives the drain
  1.5 s, so the last turns may stay unpromoted (same doc, §"Shutdown and durability"). In our harness, a process
  that loaded ONNX in-process crashed at exit ("panic: A C++ exception occurred", Bun 1.4.4). This is why omp runs
  inference in a separate worker; it did not affect omp itself.

## Proposed omp changes

Each is small and omp-side; none should be worked around in Overlord (repository rule "Delegate to omp", `AGENTS.md`):

1. **A mnemopi scope keyed on the git primary checkout**, as Hindsight already does, so every worktree of one
   repository shares a bank. Without it, mnemopi cannot serve worktree-per-ticket agents.
2. **A bank name a launcher can set per session** (an env var or flag next to `mnemopi.bank` / `hindsight.bankId`),
   so Overlord can map a workspace to a bank without generating config files.
3. **The mnemopi dense-similarity gate (`0.65`) as a setting.** On our set it costs half of the paraphrase recalls
   that an RRF fusion with a 0.5 floor finds (§2).

## How to configure Hindsight, if wanted

Only if the user decides that sessions should also keep a transcript memory, beside Overlord's own workspace memory. Put
this in `~/.local/share/overlord/agent/config.yml` for one machine, or in `OVERLAY`
(`crates/overlord/src/omp.rs:67`) for every install:

```yaml
memory:
  backend: hindsight
hindsight:
  apiUrl: https://<the user's Hindsight API, the part of the mcp.json hindsight URL before /mcp/>
  apiToken: ${HINDSIGHT_API_TOKEN}   # the form omp's docs show; never the token itself in the file
  bankId: overlord-omp               # its own bank: never `personal`, `work`, or an overlord-<workspace> bank
  scoping: per-project-tagged        # one bank; project:<repository> tags fold every worktree together (verified)
  retainMode: last-turn              # do not re-send the whole transcript every 3 turns
  retainEveryNTurns: 6
  mentalModelsEnabled: false         # avoids up to 16,000 chars of extra prompt and the reflect calls behind it
```

Sources for each key: `apiUrl`/`apiToken` and the `${HINDSIGHT_API_TOKEN}` form
([omp://memory.md](omp://memory.md) §"Hindsight remote backend"); `scoping`, `retainMode`
(`full-session|last-turn`), `retainEveryNTurns`, `mentalModelsEnabled` (`omp config list`, 19.4.11); what `last-turn`
retains ("the turns this process added since the last one … plus `retainOverlapTurns`",
[omp://tools/retain.md](omp://tools/retain.md) §"Limits & Caps"). Only `scoping` was run with these values; the rest
is **unverified** in combination.

Each setting has a matching `HINDSIGHT_*` environment variable, which overrides `config.yml`
([omp://environment-variables.md](omp://environment-variables.md) §"Hindsight memory backend"). The token needs an
environment variable that overlordd passes to its omp children. Overlord resolves the MCP token through a `!` shell
command at call time (`bank.rs:4-6`), and omp's `apiToken` has no equivalent shell-command form in the docs read.
Wiring that variable is left open (**unverified**).

## Refused

- **How `local` keys its "project".** [memory.md](omp://memory.md) says "Project-scoped summaries" without naming the
  key. It was not run, because it only processes sessions idle for 12 h or more. No conclusion is drawn about
  `local` and worktrees.
- **Hindsight's re-extraction cost when a document is replaced.** omp re-sends the session transcript under the same
  document id (verified). Whether Hindsight re-extracts all of it or only the new chunks was not found in its docs
  within this study.

## Assumptions

- "Best" means best for Overlord's many concurrent worktree-per-ticket sessions on one Mac, not for one person using
  omp in a single checkout. For that other case, mnemopi with `per-project-tagged` and `noEmbeddings` or bge-small is
  the lightest working option (§2, §5).
- Overlord's own workspace memory (Overlord's `memory.backend` setting: the same key name, stored in Overlord's
  settings, not in omp's config; default `local`) stays as it is. This study compares omp's backends with it; it does
  not re-open that decision.
- Synthetic English facts stand in for Overlord's real, partly French, memory.

## Sources

### Used

- omp 19.4.11 bundled docs, read with `read omp://…` on 2026-12-10: [memory.md](omp://memory.md),
  [mnemosyne-memory-backend.md](omp://mnemosyne-memory-backend.md), [tools/retain.md](omp://tools/retain.md),
  [tools/recall.md](omp://tools/recall.md), [tools/reflect.md](omp://tools/reflect.md),
  [environment-variables.md](omp://environment-variables.md). Support: backend list, settings, scoping, outbox,
  limits, weights.
- `omp config list` (19.4.11): settings and defaults.
- omp 19.4.11 binary (`strings`): `retainSession` (full-session re-send), `maybeRecallOnAgentStart`,
  `memoryEnabled: !restrictToolNames`.
- `@oh-my-pi/pi-mnemopi` 19.4.11 (npm): README; `src/core/beam/recall.ts:822` (gate), `src/core/beam/schema.ts`
  (embeddings stored as JSON text in `memory_embeddings`).
- Hindsight: [README](https://github.com/vectorize-io/hindsight) and [Models](https://hindsight.ai/oss/developer/models)
  (docs v1.3), read 2026-12-10; image `ghcr.io/vectorize-io/hindsight:latest` (digest `sha256:b664c536…`), run
  2026-12-10.
- Overlord at `main`: `crates/overlord/src/omp.rs`, `rpc/supervisor/child.rs`, `memory/{mod,query,recall}.rs`,
  `hindsight/bank.rs`, `backup/snapshot.rs`, `docs/plans/2026-12-07-hybrid-memory-local.md`.
- Trials: [`2026-12-10-omp-memory-backends/`](2026-12-10-omp-memory-backends/) (dataset, three benchmarks, fake
  provider, rpc driver, scoping scenario).

### Rejected

- Hindsight's LongMemEval leaderboard figures as evidence of recall quality for Overlord's use: vendor-reported, on
  conversational benchmarks, not coding-agent facts. Cited only as a claim.
- A local Hindsight recall-quality number: the bank was only partly filled (22 of 65 items) when the run was stopped
  on a host at load average 44. A number from it would mislead.
