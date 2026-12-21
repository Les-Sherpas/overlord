# Tasks row: one state-first cell

The Tasks table's row is one wide task cell (`web/src/features/sessions/TaskCell.tsx`). The Status and Progress columns are gone: status is a filter and a sort (`groupOnly`), progress is a sort, and both are drawn in the cell. PR and Age are `aside`. Every screenshot comes from the real table in Storybook (`Pages/Sessions/TaskCell`), with the same twelve synthetic tasks before and after.

## Before and after (desktop, 1440px, light)

| Before (main, `abca1475b`) | After |
| --- | --- |
| ![before](shots/before-twelve-tasks-desktop-light.png) | ![after](shots/after-twelve-tasks-desktop-light.png) |

## Narrow (820px) and phone (390px)

| | Before | After |
| --- | --- | --- |
| narrow, dark | ![](shots/before-twelve-tasks-narrow-dark.png) | ![](shots/after-twelve-tasks-narrow-dark.png) |
| phone, light | ![](shots/before-twelve-tasks-phone-light.png) | ![](shots/after-twelve-tasks-phone-light.png) |

Every other combination is in `shots/`: `{before,after}-twelve-tasks-{desktop,narrow,phone}-{light,dark}.png`, plus `after-one-task-*`.

## Critique of the row before (impeccable critique, Operate mode)

| # | Finding | Severity | Evidence (before shots) | Fixed by |
| --- | --- | --- | --- | --- |
| C1 | The CI meter of a run and the slot-chain text overlap inside the Status column. | P0 | "Rename the merge train verbs": `6/6` and "behind #959" print on top of each other; "lint…" falls to a third line. | The CI and the slot chain move to their own checks line under the summary, one line, clipped (`TaskChecksLine`). |
| C2 | The PR column's slot tag runs into the Age column. | P0 | "sl18#88", "sl18#1131": the `slot #` tag and `18s` share the same pixels. | The chip wraps between tokens (`flex-wrap`, slot tag `whitespace-nowrap`); PR width `COL.LINK` 168→208. |
| C3 | Names are cut mid-word. | P1 | `sherpas-in…structure #928`. | `middleEllipsis` removed: a long name breaks after a `-` (`<wbr>`), and under a 10rem cell the name leaves (`#928 slot #1131`); the full name stays in the tooltip and for screen readers. |
| C4 | Status and Progress compete with the title, and the CI chip stacks on the status chip. | P1 | "branch CI" over "Checks" and "Failing"; row heights from 1 to 4 lines in the Status column. | One state line (24px) over the title: ask chip, status chip, clipped reason, meter at the end. |
| C5 | No vertical rhythm: rows are 2 to 6 lines tall, cells align to the middle. | P1 | The Status cells float half-way down their rows. | Every cell is top-aligned; each line has a fixed height (state 24px, title 20px, summary 2×16px, checks 20px); an empty summary keeps its line. |
| C6 | The meters do not line up down the table. | P2 | The meter starts where the text of its cell ends. | The meter is the state line's last item, its percentage fixed-width (`4ch`, right-aligned). |
| C7 | The title wraps on 4 lines in a 250px column next to two half-empty ones. | P2 | "Cap the transcript at 10k lines…" | The Task column takes the width the two columns freed. |

## The overlap fix, exactly

- `columns.tsx`: the `status` column loses `cell`, `aside`, `size`, `minSize` and `className` and gets `groupOnly: true` (filter, group-by and sort stay). The `progress` column loses `cell`, `aside`, `from: "lg"` and its sizes and gets `groupOnly: true` (sort stays, behind `panel.section.progress`). The `name` column draws `TaskCell` and declares `primaryAbove` (`TaskStateLine`) and `primaryBelow` (`TaskChecksLine`), with `[td&]:align-top`.
- `BodyRow.tsx` / `features.ts`: new column meta `primaryAbove` / `primaryBelow`. The table draws them in the primary cell **beside** the row's `<a>`, never inside it (`PrimaryCell`: `flex flex-col gap-1`, the above line `relative order-first`, so it renders first and comes after the link in the DOM). That is the P0 the earlier attempt stopped on: a chip or a link inside the row's anchor is invalid HTML, adds a second tab stop and doubles the click. Now the title and the summary are the link, the state and checks lines keep their own controls, and a click on their words still opens the row (the row forwards it).
- `CiProgress.tsx`: `compact` no longer wraps (`flex-wrap gap-y-1` and the line-break span removed), so a run is one line.
- `LinksCell.tsx`: the chip wraps between tokens (`flex-wrap gap-x-1 gap-y-0.5`); the slot is `whitespace-nowrap`; the cell is `overflow-hidden` and, from `sm`, an `@container/links` where `@max-[10rem]/links:hidden` drops the repository's name.
- `columnScale.ts`: `COL.LINK` 168→208 (a repository, a number and a slot tag fit one line).

## Checks

- `bun run typecheck` clean; `bun run lint` clean (biome, `--error-on-warnings`).
- `vitest --project unit src/features/sessions src/features/table`: 213/213. Three tests updated to the new contract: no Status or Progress header, chip and meter and summary in the task cell, nothing interactive inside the row's link, status filtered from the toolbar's Filter.
- The `Pages/Sessions/TaskCell` stories' `play` (`rowContract`) checks the rendered table in the browser: no Status or Progress header, no control inside `a[data-primary]`, the meter on the status chip's line (centres within 2px). I checked that it catches a regression by flipping one assertion: the story then fails.
- Measured in the browser at 1440, 1024, 820 and 700px (the right edge of every visible element against its box): no state line, checks line or cell overflows. The one overrun is the slot tag's copy button, whose transparent hover pad (`CopyText`, `-mx-1`) passes the chip's edge by 4px; the tag itself stays inside.
