# Ticket panel: the state line, progress with its confidence, and tidier facts

The Tasks page's ticket panel now follows your annotated screenshot. The watcher still computes the same things; only how the panel draws them changed (`web/src/features/sessions/TicketPanel.tsx`, `progress.tsx`).

## What changed

| | Before | After |
|---|---|---|
| State | two rows, State and Before | one line `[before] → [now] : reason`, using the table's chips. The reason is what a waiting state waits on, "no reason recorded" for a blocked state with none, otherwise the summary. A long reason is cut to the line and opens in full on hover, tap or Enter. On a narrow panel it drops under the chips. |
| Progress | a bar, plus separate Confidence and Why rows | one bar with the confidence drawn as its margin of error: ±(1 − confidence) × 50 points. It is solid up to the low end, lighter up to the progress, has a marker at the progress, and is faint up to the high end. The Tasks table's Progress column draws the same bar. |
| Accessible name | "70%" | `Progress 70%, confidence 80%`, with the value text `70%, ±10 points, confidence 80%` |
| Why | a row of text | an info icon beside the bar that opens on hover, tap, or Enter/Space by keyboard. It shows the numbers, what the light part of the bar means, and the watcher's reason. |
| Updated | a row at the bottom | beside the live pill, as "Updated 20m ago" with the exact timestamp in its tooltip |
| Chat | the link "Open the chat working on it" at the bottom | an outline button with an icon, "Open chat", top right, named "Open chat with <session>" for screen readers |
| Last error | always a row, "—" when there was none | a danger card under the header, only when there is an error |
| Bar when the watcher is stale | green | the warn tone, as in the table |

_Screenshots for this report stay in the repository's private archive._
