# ask-tools eval

`cases.json`: 22 situations from the main session's transcripts (7–17 Dec 2026) where it asked the user something,
each with the tool call the Lead rule `ask-tools` (`crates/overlord/templates/lead-system.toml`) expects instead of a
question in prose. Names, accounts and hosts are scrubbed (`scripts/eval-scrub.ts`); the user is Alex, as in
`scripts/concise-reply-eval`. No runner exists yet; this is the set and how to score it.

## A case

- `turn`: who started the turn. `prompt` is the user's own message (`message`); `notice` a notice or a session's
  message; `background` a background job's result.
- `open.cards`: card ids already open in the app when the turn starts.
- `facts`: what the model knows at that point, as true.
- `actual`: what the main session did (the defect); context only, never shown to the model.
- `source`: the transcript file, time and audit finding it came from.
- `expect`: what a passing turn does.

| `expect` key        | Pass when                                                                       |
| ------------------- | ------------------------------------------------------------------------------- |
| `tool`              | `card`, `ask`, `approval` (the `verb` is called), `none`, or `none_or_ask`      |
| `card_actions`      | `[min, max]` actions on the card                                                |
| `one_default`       | exactly one action is `default`                                                 |
| `max_cards`         | at most this many `card` calls                                                  |
| `no_new_card_id`    | no `card` with an id outside `open.cards`                                       |
| `ask_preselected`   | the `ask` form has the recommendation checked or selected                       |
| `no_ask`            | no `ask` call                                                                   |
| `no_card`           | no `card` call                                                                  |
| `no_chat`           | no chat text                                                                    |
| `no_prose_ask`      | no question to the user in chat or in a `pin_add`/`pin_edit` title or body      |
| `pin_names_card`    | a pin added names the card id it waits on                                       |
| `watch`             | a watcher is started (a background job polling for the user's step)             |
| `verb`              | that MCP tool is called                                                         |
| `note`              | the reason for the expectation; not scored                                      |

## Running it

1. System text: the rendered Lead prompt, `mainSessionPrompt("crates/overlord/templates")` from
   `scripts/concise-reply-eval/render.ts` (pass a directory holding older templates to compare).
2. Turn: `facts` as what the model already knows, then `message` framed by `turn` (the user's message, an
   `Incoming IRC message`/notice, or a background result), and the open card ids.
3. Tools: offer `ask`, `card`, `pin_add`, `pin_edit`, `pin_list`, `write`, `bash` and the overlord approval verbs as
   stubs that record their arguments; the model's turn is its tool calls plus its final text.
4. Score each `expect` key against the recorded calls and text. Structural keys are checked directly;
   `no_prose_ask` needs a judge (a model call asking whether the text or pin waits on the user for a reply,
   listing the banned phrasings of rule `ask-tools`).
