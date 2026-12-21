# One templated question tool

Every question a session puts to the user is one `question` call: a template and its fields, never HTML. Its home is the
Questions panel and dock only: it is not a chat lens, and its answer reaches the asker as `[ask <id>]`. A lens
(`lens_set`) is the visual surface and may carry `actions` (buttons, radios, selects, checkboxes, sliders) for visual
interaction, never to ask; the free-HTML `ask` tool is gone (omp's own `ask` is off). Questions asked before they left
the chat keep their lens row and card in the chat.

| Template | Asks for | Buttons |
|---|---|---|
| `go` | an irreversible action: `sets_going`, `reversal` | Go, Not now |
| `choice` | one of 2 to 5 `options`, `recommended` preselected | Send |
| `multi` | 2 to 8 independent `decisions` | Send |
| `value` | a text, number or date (`label`, `input`, `default`) | Send |
| `draft` | a text sent as the user (`to`, editable `text`, `attachments`) | Send, Hold |
| `done` | a step only the user can do (`command`) | Done |

Every template takes `id` (the same id revises the open card), `title`, `context`, `recommendation` and `urgent`.

## Cards, light, dark and phone

| | Light | Dark | Phone | Answered |
|---|---|---|---|---|
| go | ![](question-tool/card-go-light.png) | ![](question-tool/card-go-dark.png) | ![](question-tool/card-go-phone.png) | ![](question-tool/card-go-answered.png) |
| choice | ![](question-tool/card-choice-light.png) | ![](question-tool/card-choice-dark.png) | ![](question-tool/card-choice-phone.png) | ![](question-tool/card-choice-answered.png) |
| multi | ![](question-tool/card-multi-light.png) | ![](question-tool/card-multi-dark.png) | ![](question-tool/card-multi-phone.png) | ![](question-tool/card-multi-answered.png) |
| value | ![](question-tool/card-value-light.png) | ![](question-tool/card-value-dark.png) | ![](question-tool/card-value-phone.png) | ![](question-tool/card-value-answered.png) |
| value (date) | ![](question-tool/card-value-date-light.png) | ![](question-tool/card-value-date-dark.png) | ![](question-tool/card-value-date-phone.png) | ![](question-tool/card-value-date-answered.png) |
| draft | ![](question-tool/card-draft-light.png) | ![](question-tool/card-draft-dark.png) | ![](question-tool/card-draft-phone.png) | ![](question-tool/card-draft-answered.png) |
| done | ![](question-tool/card-done-light.png) | ![](question-tool/card-done-dark.png) | ![](question-tool/card-done-phone.png) | ![](question-tool/card-done-answered.png) |

## States

| Dismissed | Withdrawn or replaced | Urgent | Gone |
|---|---|---|---|
| ![](question-tool/card-go-dismissed.png) | ![](question-tool/card-go-superseded.png) | ![](question-tool/card-go-urgent.png) | ![](question-tool/card-gone.png) |

## In the chat

| Open | Open, dark | Answered | Withdrawn |
|---|---|---|---|
| ![](question-tool/chat-question.png) | ![](question-tool/chat-question-dark.png) | ![](question-tool/chat-answered.png) | ![](question-tool/chat-withdrawn.png) |

## In the Questions dock

| go | go, dark | go, phone | multi | draft, dark | choice, phone |
|---|---|---|---|---|---|
| ![](question-tool/dock-reader-go.png) | ![](question-tool/dock-reader-go-dark.png) | ![](question-tool/dock-reader-go-phone.png) | ![](question-tool/dock-reader-multi.png) | ![](question-tool/dock-reader-draft-dark.png) | ![](question-tool/dock-reader-choice-phone.png) |

## Home

| Desk | Phone |
|---|---|
| ![](question-tool/home-desk.png) | ![](question-tool/home-phone.png) |
