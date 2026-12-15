# Status column: fact first

Tasks table, Status column (`web/src/features/sessions/columns.tsx` `StatusCell`). Chosen by Loup from four alternatives
(A fact first, B tag as gauge, C icon lane, D one ranked line); A built.

## Critique of the column before

- The watcher's tag held the bordered chip, the strongest mark in the cell; the fact to act on (CI failed, a wait) was
  the muted line under it.
- Truncation: the chip cut to `researc…` under ~180 px; the reason wrapped at a random word.
- The CI bar and the Progress bar sat at different heights; cells centred vertically, so Status did not line up with
  the task title.
- A row with no state lost its first line.
- Reduced motion was already right (no sweep, no ping) and is kept.

## The rule now

Line 1 is the one fact that matters now, chip-less, in its tone: CI of a pull request whose checks run or failed
(compact meter, `3/6`, time left else elapsed, a failure by its check's name), else what the ticket waits on, else the
state tag itself. Line 2 is the state tag, muted, when line 1 said something else; under CI, the wait reason follows
it. Status and Progress cells are top-aligned with the title. An ask chip and the watcher's stale mark stay above.

| | Light 1440 | Dark 1440 | Light 1024 |
| --- | --- | --- | --- |
| Before | ![](2026-12-14-status-column/before-light-1440.png) | ![](2026-12-14-status-column/before-dark-1440.png) | ![](2026-12-14-status-column/before-light-1024.png) |
| After | ![](2026-12-14-status-column/after-light-1440.png) | ![](2026-12-14-status-column/after-dark-1440.png) | ![](2026-12-14-status-column/after-light-1024.png) |
