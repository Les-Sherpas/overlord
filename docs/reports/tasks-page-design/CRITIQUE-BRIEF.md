# Tasks page redesign — critique brief (for independent critics)

You are critiquing a **design mockup** of overlord's Tasks page (`/tasks`, the "Open tasks" list). Judge the
direction you are assigned only. Be independent: do not soften, do not praise to be nice, and do not assume the
designer's rationale is right.

## What exists today (verified in source, not hearsay)
The page is `web/src/features/sessions/TicketsPage.tsx` + `columns.tsx`. Columns today: ID / Task / Status / Progress
/ PR. Defects Loup reported and I confirmed by reading the code:
- **D1** Status cell wraps to 6+ lines and drives uneven row height (`StatusCell` stacks AskChip + TaskStatusChip +
  TaskConditionLine + BlockedByChain + CiProgress bars in a `flex-col`).
- **D2** Progress bar floats mid-row, its percentage far from the bar (`ProgressCell`).
- **D3** PR column is a ragged pile: many PRs each with a nested `MergeSlotTag` chip, "closed" strikethrough rows, at
  inconsistent indents (`LinksCell`).
- **D4** Duplicate numbers: the subtitle says "PRs #78, #523, #80 and #525 are merged" while the column repeats them.
- **D5** #913 / #912 read identical.
- **D6** No hierarchy: title, subtitle, date, status, PR links near the same weight.
- **D7** Progress % shown for waiting tasks (97% waiting is meaningless).
- **D8** Progress % + spinner for tasks with no PR.
- **D9** "closed" strikethrough rows sit inside the open band.

## Design system the app holds every screen to (DESIGN.md at repo root)
- Operate surface: calm at rest, loud only on a state that needs the owner. **Stay quiet until called**: a screen at
  rest shows neutrals and primary only; a status tone appears only on a row whose state it names; only the attention
  classes (stopped/danger, stuck/warn, asking/info) tint a row and take the 2px left cursor line — working and
  merging are the screen at rest.
- One shared list-page shape for Tasks/Messages/Processes/Roles/Schedules/merge queue: toolbar in the page header, one
  table. Rows 14px with faint hairlines. One monospaced grid (Geist Mono). 4px spacing grid.
- Controls 32px; body 14px; secondary facts 11px meta; tabular numerals for counts/durations/ages.
- **Pages are fluid**; the List page may use a right dock/panel (rule `panel-right-zone`), but a fixed side column is
  not what the app does at the desk — the dock is a tab host.
- Two atomic components the page must reuse, not fork: `ProgressBar` (base UI progress with a confidence band) and
  `TaskStatusChip`/`Badge` (square tags, not pills; tones from the token layer). Buttons are `Button`
  (`web/src/components/atoms/Button.tsx`). A sibling ticket `feat/slot-vs-pr-distinct` already makes a merge slot
  (`MergeSlotTag`, reading `slot #NN`) visually distinct from a pull request (`#NN`, a primary link) — assume it lands;
  do not re-solve it.

## Mockups
One HTML artifact renders all three directions with the same seven synthetic tasks through different models:
`docs/reports/tasks-page-design/directions.html`. Screenshots:
`docs/reports/tasks-page-design/shots/<DIR>-{desktop,phone}-{light,dark}.png` and `.../00-today.png` (today's page).
Try to read your direction's screenshots; if your tools cannot show images, critique from the HTML/CSS and the source
above and say so.

Directions:
- **A · Ledger** — keep the table and its columns; make the status one clipped line, the progress inline with its
  number and blank when it would lie, the PR stack collapse merged PRs to "+N merged", and give title a 14px/600 line
  with everything else 11–12px muted.
- **B · Signals** — drop the vertical rules; each row reads state → task → signals. The status is a tone-coloured verb
  phrase first and leftmost; the attention tint + 2px line is used; the progress meter sits under the title; PRs are a
  chip cluster on the right.
- **C · Master/detail** — the list becomes a uniform 44px selector (state dot, title, signal dots); everything else
  (wait sentence, progress, every PR line, age) moves into the side panel the page already opens.

## What to return (structured, per direction)
1. A Nielsen heuristic score: 10 heuristics, each 0–4, total /40, and the band (Excellent ≥36, Good 30–35,
   Acceptable 24–29, Poor <24).
2. A cognitive-load note: which of its 8 checks the direction fails (single focus, chunking, grouping, visual
   hierarchy, one thing at a time, minimal choices, working memory, progressive disclosure).
3. Findings, each with a severity (P0 blocks the goal, P1 fix before shipping, P2 worth fixing, P3 polish), stating
   the concrete defect and the concrete fix. Include what is *good* only where it is a real strength, marked ✓.
4. Which of D1–D9 your direction resolves and which it leaves open.
Be concrete and terse. No preamble.
