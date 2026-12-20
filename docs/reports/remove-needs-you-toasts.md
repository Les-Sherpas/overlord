# A session's question no longer pops up over the panel

A new ask used to raise a "NEEDS YOU · <session>" pop-up at the top of the panel. It repeated what the panel already
shows: the Questions dock, the header's `?` counter, the task row's "Asks you" chip, the bell's purple count and the
notification centre's Needs you section. It is gone, with everything only it used (the `decision` notice kind, the asks
watcher in `NotifyShell`, `askKey`/`removeByKey`, the pop-up queue's ranking, `firstSentence`).

## Verified

The panel at the desk, then a third ask raised from "Parole": the bell goes from 2 to 3 and the `?` counter from 4 to 5,
and nothing pops up (no `alert`, no `alertdialog` on the page).

![Light theme, after the question was raised](remove-needs-you-toasts/raised-light.png)

![Dark theme, after the question was raised](remove-needs-you-toasts/raised-dark.png)

## The other notices, checked for the same redundancy

| Notice | Where it shows | Redundant? |
| --- | --- | --- |
| A failure the owner caused (`postFailure`, an `error` with cause `you`) | the one pop-up left, top centre | No: the outcome of the owner's own click, shown nowhere else. Kept. |
| Undo bar (a sent answer held, a panel action that can be undone) | the work slot above the composer, not over the panel | No: the only way to undo. Kept. |
| Receipt (a success the owner caused) | the work slot, 1.2 s, then gone | No: short confirmation of the owner's own click. Kept. |
| Progress line (a panel action in flight) | the work slot | No. Kept. |
| Approval outcomes, agents' FYIs, system failures, warnings | the notification centre only, never a pop-up | Not a pop-up: nothing to remove. |
