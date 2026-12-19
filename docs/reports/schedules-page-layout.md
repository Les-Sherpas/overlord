# Schedules page: name column collapse

Cause: with a panel open (or a narrow window) the sized columns (Runs, Does, State, Next, Last run) took the whole table, leaving Name below its floor; `table-fixed` then drew it one letter wide. Fix: optional columns declare `fromRoom` (the measured table width they need) and step aside before Name loses `COL.TITLE_FLOOR`; Name wraps by word. Run-slug collision: two `schedule.dispatch` runs of one minute now pick their slug one after the other (`-2` suffix) instead of failing. Last run already shows the newest run (`runs[0]`).

| | Light | Dark |
|---|---|---|
| Before, beside a panel | ![](schedules-page-layout/before-dock-light.png) | ![](schedules-page-layout/before-dock-dark.png) |
| After, beside a panel | ![](schedules-page-layout/after-dock-light.png) | ![](schedules-page-layout/after-dock-dark.png) |
| After, phone | ![](schedules-page-layout/after-phone-light.png) | ![](schedules-page-layout/after-phone-dark.png) |
