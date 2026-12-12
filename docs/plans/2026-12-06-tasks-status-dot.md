# Tasks table: an activity dot before the title, Status is the watcher's tag with its reason below

Ticket `tasks-status-dot`. The user specified the shape: build it as stated, then `impeccable critique` the result.

## Contract

- **Activity** (`web/src/features/sessions/activity.tsx`, new): what the omp session on a ticket is doing, as the
  session host reports it. One closed union, ranked for sort and filter:
  `stopped | incident | asking | working | starting | idle | none`.
  - `stopped`: the ticket's session has no home on the host (`status.sessions[].pane_gone`) or no row in `status`.
  - `incident`: the supervisor holds an open provider incident for the session (`status.incidents[].session`): the
    provider errors and omp retries.
  - `asking`: the host's word `blocked` (`session_host::status_word`: the session holds a form).
  - `working`: the host's word `working` (in a turn).
  - `starting`: a home but no word yet (`status: null`: its first `get_state` has not answered).
  - `idle`: the host's word `idle` (settled), and any word the host adds later that this union does not know.
  - `none`: an open ticket no session is on: unassigned, or queued behind its session's current ticket.
  - Closed ticket: no activity (`null`), no dot, an empty slot of the dot's width so titles stay aligned. Its session
    has moved on or ended, so any colour would claim a state that is no longer the ticket's.
  - Precedence: closed → none (no session / not current) → stopped → incident → host word.
- **Dot** (`ActivityDot`): `size-2` circle before the title on the title's first line, `title` and `aria-label` naming
  the activity ("Session working"). Tokens: working `bg-ok-core` (pulse, still under reduced motion), asking
  `bg-info`, incident `bg-warn-core`, stopped `bg-destructive-core`, idle `bg-subtle-foreground`, starting a dashed
  `border-subtle-foreground` ring, none a hollow `border-subtle-foreground` ring.
- **Rows**: `TicketFacts` gains `host: ReadonlyMap<string, string | null>` (session → host word) and
  `incident: ReadonlySet<string>`; `SubjectRow` gains `activity: Activity | null`, computed in `subjectRow`.
  `SubjectRow.status` stays: the Inbox's task pill and the open band order still read it.

## Changes

1. `columns.tsx`
   - `TitleCell`: `ActivityDot` before the title, in a flex row with the title (the dot never wraps away from it).
   - Delete the `status` column and `StatusCell`. New column `activity` (label "Activity", `groupOnly`, `filter`,
     `filterFn: oneOf`, `valueLabel` = activity word, sorted by rank): filterable, never drawn as a column.
   - The `state` column becomes id `status`, label "Status": the `StateTag` chip alone (no inline reason), then
     the reason line under it: `waitingOf(row)` (overlordd's fact, linked) when present, else the watcher's
     `waiting_on` for `waiting`/`blocked` (blocked with none: `NO_REASON`). Visible on phone (`from` dropped) so
     the reason line wraps there. No state and no reason: a dash.
   - `waiting` search column comment: drawn under the Status chip; it also searches `waiting_on`.
   - "Group: Open or closed" (`band`) unchanged.
2. `tag.tsx`: export `waitReason(tag, reason)` (the reason a `waiting`/`blocked` chip says; "" for other tags).
3. `TicketPanel.tsx`: the head's `StatusBadge` becomes the dot plus its word; the "State" fact becomes "Status".
4. `SessionsPage.tsx`: the view's default filters/hidden columns naming `state`/`status`, if any, follow the ids.
5. Stories: `SessionsPage.stories.tsx` gains rows covering every activity; new `ActivityDot.stories.tsx`.
6. Tests: `status.test.tsx`/new `activity.test.tsx` pin the precedence; `sessions.test.tsx` updates the column
   header, filter ("Filter Activity" → Stopped; "Filter Status" → tag), the reason line under the chip, the panel's
   "Status" fact; e2e `panel.spec.ts` closed row asserts no dot instead of the "Done" pill.

## Not changed

Inbox task pill, Roles, chat header and Home "Needs you" keep `StatusBadge` (session status there, no tag beside it,
so nothing duplicates).

## Verify

`just web-gate`; screenshots wide and phone, light and dark, from `just web-fake`.
