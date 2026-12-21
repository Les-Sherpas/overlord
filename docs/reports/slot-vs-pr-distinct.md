# Merge slot vs pull request number

A task's row read `#1077 #88`: the pull request and its merge slot as the same monospace `#NNN`, told apart only by
colour. The merge slot now has its own mark, everywhere the two appear together:

- **PR column (Tasks table):** the pull request stays a primary link (`#1077`); the slot is an outline mono tag
  `slot #88` on its own line under it, still copied on click.
- **Ticket panel:** the slot's line is the same tag followed by its state (`slot #87 preparing its pull request`).
- **Screen readers:** the link is "pull request #1077" (panel: "Pull request overlord #1077"), the slot "merge slot
  #88"; the merge queue board's number is read "Merge slot #452".

Choice: the design system's `Badge` (`variant="outline"`, `font="mono"`), no new token; the PR column puts the tag on
its own line because the column is too narrow for the PR and the tag on one line, so it wraps the same way on every
row. Reversible in `web/src/features/sessions/MergeSlotTag.tsx`.

## Tasks table, PR column

| Before | After |
| --- | --- |
| ![before, light](slot-vs-pr-distinct/before-table-light.png) | ![after, light](slot-vs-pr-distinct/after-table-light.png) |
| ![before, dark](slot-vs-pr-distinct/before-table-dark.png) | ![after, dark](slot-vs-pr-distinct/after-table-dark.png) |

## Ticket panel, desk

| Before | After |
| --- | --- |
| ![before, light](slot-vs-pr-distinct/before-panel-desk-light.png) | ![after, light](slot-vs-pr-distinct/after-panel-desk-light.png) |
| ![before, dark](slot-vs-pr-distinct/before-panel-desk-dark.png) | ![after, dark](slot-vs-pr-distinct/after-panel-desk-dark.png) |

## Ticket panel, phone (390 px)

The PR column is not drawn on a phone; the panel is where the two numbers meet there.

| Before | After |
| --- | --- |
| ![before, light](slot-vs-pr-distinct/before-panel-phone-light.png) | ![after, light](slot-vs-pr-distinct/after-panel-phone-light.png) |
| ![before, dark](slot-vs-pr-distinct/before-panel-phone-dark.png) | ![after, dark](slot-vs-pr-distinct/after-panel-phone-dark.png) |
