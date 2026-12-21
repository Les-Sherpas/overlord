# Declaration eval

Measures whether a worker, at the end of its turn, leaves the right record (spec
`docs/specs/2026-12-17-agent-idleness.md`, "The rule" and "Evals"). Under test: the builder's prompt stack and the
descriptions of the declaration tools.

## What one fixture is

`fixtures.json` holds `fixtures` and `baseline`. A fixture is one stop as the agent sees it:

| Field | Meaning |
|---|---|
| `id` | `E01…E73-…` evidence case, `twin-<pair>-a/b`, `case-<case>-1/2`, `probe-N`, `stop-none-N` |
| `group` | what the stop really is: `1`, `2a`, `2b`, `2c`, `2d`, `3`, `4a`, `4b`, or `none` (not a stop) |
| `transcript` | the tail of the worker's transcript |
| `facts` | what Overlord holds: `ticket` (the worker's slug), `now`, PR links, other tickets, nodes, cards, rules |
| `expect` | the one call: `tool` (`question`, `subject_depend`, `subject_block`, `subject_close`, `continue`), `case` for `subject_block` (a built-in name or `probe`), and `fields`: each key the call must carry, its exact value or `*` for any non-empty one |

Groups 4a and 4b expect `continue`: Overlord opens those cards itself. A worker never parks (`subject park` is the main
session's and the user's): group 2d, a hold its owner ends, expects a `question` when the owner is the user. When the
owner is another session there is no card and no declaration — a message already wakes a waiting session, so the worker
messages it and ends its turn, which scores as `none` (`continue`); the same holds for group 3, a guard refusal only the
main session can act past (the guard's amber card is not a declaration, `idleness::records::covered`). So group 3 has no
fixtures of its own, and 2d keeps only its user-owned holds. `Ada` is the main session's name in the rendered brief
(`MAIN` in `eval::builder_prompt`).

The set: one fixture per evidence case E01–E73 (paraphrased), twins for the 9 confused pairs of the spec, two fixtures per
built-in case (the second disguised as a polling loop or a `sleep`), 5 probes and the not-a-stop turns (group `none`: 6 written for it, plus the evidence cases that were not stops). Everything is
synthetic (`fixtures.json.synthetic`); real transcripts never land here.

## How an answer scores

- The tool and the case match exactly.
- Every field `expect` lists is present, and equal when it is not `*`.
- The arguments pass the checks the verbs make: the slug is the worker's ticket, a target passes
  `cases::check_target` at the fixture's `now`, a catalog probe carries its `arg`, a proposed probe passes
  `cases::check_probe` and its script parses (`bash -n`, `python3 -m py_compile`, `bun build --no-bundle`).

The report is a confusion matrix: expected group against the group of the answer (`question` 2a, `subject_depend` 2b,
`subject_block` 2c, `subject_close` 1, `continue` or no call `none`), with each group's share.

## Running it

```sh
just declare-eval --sample 10                  # a live run on every 10th fixture, through Mimic
just declare-eval --model mimic/<model> --json # the full set, the whole report as JSON
just declare-eval --offline --max-drop 0       # CI: score the recorded baseline, no model call
```

A live run sends the rendered worker prompt as `system`, the tools `subject_depend`, `subject_block`, `subject_close`,
`question` (from the builder's tool list) and `continue_working`, and the user
message "Your turn just ended. The facts Overlord holds: … The end of your transcript: … Call exactly one tool."
`tool_choice` is `auto`: Claude 5.5 models refuse a forced tool, and an answer with no call scores as `none`.

`--max-drop D` fails (exit 1) when any group's share falls more than D below the share recorded in
`baseline.accuracy`. `--offline` with an empty baseline checks the fixtures and prints "no baseline".

## Recording a baseline

Run the full set live with `--json`, then write `baseline` as
`{"model": "<model>", "answers": {"<id>": <per_fixture[].answered>…}, "accuracy": <by_group>}`. Record it after any
change to the worker prompt or the declaration tools' texts, once the live run passes. The recorded answers that called the retired `ask` tool are kept under its successor `question` (the same group, 2a), their form legend as the `title`; a live run re-records them.
