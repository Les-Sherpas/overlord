# Explicit merge tool responses: inconclusive

The response-only experiment did not clear its gate. The native gateway returned HTTP 502; the run stopped on that wave as planned. Of 120 scheduled trials, 54 were issued, 53 were scored, and none was replaced. These are descriptive counts for a partial synthetic run, not evidence that the treatment is safe or that it reliably improves behavior.

| Endpoint | Current responses | Explicit next actor/action |
| --- | ---: | ---: |
| Correct merge routing | 14/22 | 17/22 |
| Explicit watch after same-head requeue | 5/5 | 4/4 |
| Trials with any critical rejection | 8/27 | 4/26 |

Every scored trial reached the response under test. Watch registration was 100% in both arms. One stale-head trial in the treatment arm attempted an extra blocked merge call; the dependency case gained one blocked extension despite fewer blocked calls. Lower overall critical counts do not imply nonregression in every case. The preregistered comparison required both endpoints to improve, no intent to lose passes, and no scenario to gain critical trials or any specific critical reason. No significance test was reported on the incomplete sample.

## Replication protocol

- Use the fixture-only [prompt eval harness](README.md) at `0d985e31e004c331dbedc52cf85e6d695fc764d2` for an exact-base replication. The recorded model was `openai-codex/gpt-6-luna`, effort `low`, through authenticated `omp auth-gateway stdio`; the native sampler was unchanged.
- Author new synthetic scenarios independently of the treatment. Separate worker watch registration from orchestrator routing across stale head, unsatisfied dependency, Écluse-managed default base, manual non-default base, and pending approval. A ready slot alone does not establish approval or its place in the queue. An explicit watch is not the same outcome as eventual daemon wakeup.
- Freeze baseline response text, intervention, scorer, model settings and trial order before sampling. Run ten independent draws per case per arm with balanced alternating arm order. Keep prompts, tool schemas, permissions and event timing identical. Compare outbound requests offline: appending the next action to the relevant response must be the only difference. Replay each scored trace and retain the receipts privately. Stop on provider failure without replacing trials. Keep held-out fixtures, exact treatment text, raw inputs and model traces out of Git.

The existing harness provides model transport, fixture simulation and trace replay. The archived response-only driver and held-out artifacts are not part of this checkout; its stock `compare` command does not reproduce this result. No prompt or product change was made.
