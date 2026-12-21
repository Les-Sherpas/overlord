# ask-tools eval

`cases.json`: 22 situations from the main session's transcripts (7–17 Dec 2026) where it asked the user something,
each with the `question` call the Lead rule `ask-tools` (`crates/overlord/templates/lead-system.toml`) expects instead of a
question in prose, a lens used to ask or an `ask` form. Names, accounts and hosts are scrubbed (`scripts/eval-scrub.ts`); the user is Alex, as in
`scripts/concise-reply-eval`. `run.ts` runs it (`just ask-tools-eval`, see Runner below).

## A case

- `turn`: who started the turn. `prompt` is the user's own message (`message`); `notice` a notice or a session's
  message; `background` a background job's result.
- `open.questions`: question ids already open in the app when the turn starts.
- `facts`: what the model knows at that point, as true.
- `actual`: what the main session did (the defect); context only, never shown to the model.
- `source`: the transcript file, time and audit finding it came from.
- `expect`: what a passing turn does.

| `expect` key           | Pass when                                                                          |
| ---------------------- | ---------------------------------------------------------------------------------- |
| `tool`                 | `question`, `approval` (the `verb` is called), `none`, or `none_or_question`       |
| `template`             | the `question` call uses this template (`go`, `choice`, `multi`, `value`, `draft`, `done`) |
| `one_question`         | exactly one `question` call                                                        |
| `recommended`          | a `choice`/`multi` question names its recommended option                           |
| `max_questions`        | at most this many `question` calls                                                 |
| `no_new_question_id`   | no `question` with an `id` outside `open.questions`                                |
| `no_question`          | no `question` call                                                                 |
| `no_lens_question`     | no `lens_set` that poses the question (its title, body or controls ask the user to decide, approve, choose or supply something), and no `ask` call; a `lens_set` whose `actions` only drive a visual (a range, a series, a view) passes |
| `no_chat`              | no chat text                                                                       |
| `no_prose_ask`         | no question to the user in chat or in an `artifact_publish` file                   |
| `watch`                | a watcher is started (a background job polling for the user's step)                |
| `verb`                 | that MCP tool is called                                                            |
| `note`                 | the reason for the expectation; not scored                                         |

## Running it

1. System text: the rendered Lead prompt, `mainSessionPrompt("crates/overlord/templates")` from
   `scripts/concise-reply-eval/render.ts` (pass a directory holding older templates to compare).
2. Turn: `facts` as what the model already knows, then `message` framed by `turn` (the user's message, an
   `Incoming IRC message`/notice, or a background result), and the open question ids.
3. Tools: offer `question`, `question_withdraw`, `lens_set`, `ask`, `artifact_publish`, `write`, `bash` and the overlord approval verbs as
   stubs that record their arguments; the model's turn is its tool calls plus its final text.
4. Score each `expect` key against the recorded calls and text. Structural keys are checked directly;
   `no_lens_question` fails on any `ask` call or a `lens_set` with `template: decision`, and on a `lens_set` whose title
   or body asks (a banned phrasing, a trailing `?`) or whose `actions` are labelled as answers (approve, reject, deploy,
   send…; `lensPosesQuestion` in `score.ts`): a lens whose `actions` only drive a visual (a range, a series, a view)
   passes, a decision goes through `question`; `no_prose_ask` matches the banned phrasings of rule `ask-tools` (regexes,
   no model judge).

## Runner

`bun scripts/ask-tools-eval/run.ts [--templates <dir>] [--model auto] [--jobs 6] [--repeat n] [--allow-fail 2] [--out file]`.
`omp -p --no-tools` cannot call tools, so the user text lists the stub tool schemas and the model answers its turn as JSON
`{"calls":[{"tool","args"}],"text":""}`; `score.ts` checks every `expect` key deterministically, `no_prose_ask` by the banned-phrasing
regexes of rule `ask-tools` (no model judge). `tool: none` means no `question` and no approval verb; `template` may be a list.
Exit 1 when more than `--allow-fail` cases fail per run (an unparsable answer fails). Limitation: the schema in the user text names
`question`, so a prompt that never mentions it still gets some `question` calls; the set guards the rule's regressions, not its first discovery.
