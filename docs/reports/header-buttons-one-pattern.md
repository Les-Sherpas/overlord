# Header buttons: one pattern

The cyan square on the Schedules header (and the same on Messages) was the page's primary action folded to an icon: a
`Button` on the primary fill with `@max-3xl/toolbar:text-primary`, so its plus was painted in the fill's own colour.
Under 768px of toolbar every header control is now the header icon button's box: outline border, card fill, muted icon,
`--header-control-h` square, the Button atom's focus ring. The page's primary action keeps its colour on the icon only.

- `HeaderToolButton` (`web/src/features/table/HeaderToolButton.tsx`, story `Molecules/Table/HeaderToolButton`): a page's
  tool, label on the primary fill or the outline from `@3xl`, the header icon button's box under it. Add schedule, New
  todo and the secondary tools (Mark seen) use it.
- `COMPACT_ICON` folds Search, Filter and View to the same muted icon as the edge's `HeaderIconButton`.
- The page header's back arrow on a phone is a `HeaderIconButton`.
- `headerButtonGuard.test.ts` fails on any new header-sized button (`size="header"`, `size="icon-header"`,
  `COMPACT_ICON`) outside the shared components and the listed bars.
- Stories: `WithHeaderEdge` and `WithHeaderEdgeDark` on Schedules, Messages and Tasks (the shell's edge buttons).

Narrow (900px window, compact toolbar) and wide (1300px):

| Page | Theme | Width | Before | After |
| --- | --- | --- | --- | --- |
| Schedules | light | 900px | ![before](header-buttons-one-pattern/before-schedules-light-900.png) | ![after](header-buttons-one-pattern/after-schedules-light-900.png) |
| Schedules | light | 1300px | ![before](header-buttons-one-pattern/before-schedules-light-1300.png) | ![after](header-buttons-one-pattern/after-schedules-light-1300.png) |
| Schedules | dark | 900px | ![before](header-buttons-one-pattern/before-schedules-dark-900.png) | ![after](header-buttons-one-pattern/after-schedules-dark-900.png) |
| Schedules | dark | 1300px | ![before](header-buttons-one-pattern/before-schedules-dark-1300.png) | ![after](header-buttons-one-pattern/after-schedules-dark-1300.png) |
| Messages | light | 900px | ![before](header-buttons-one-pattern/before-messages-light-900.png) | ![after](header-buttons-one-pattern/after-messages-light-900.png) |
| Messages | light | 1300px | ![before](header-buttons-one-pattern/before-messages-light-1300.png) | ![after](header-buttons-one-pattern/after-messages-light-1300.png) |
| Messages | dark | 900px | ![before](header-buttons-one-pattern/before-messages-dark-900.png) | ![after](header-buttons-one-pattern/after-messages-dark-900.png) |
| Messages | dark | 1300px | ![before](header-buttons-one-pattern/before-messages-dark-1300.png) | ![after](header-buttons-one-pattern/after-messages-dark-1300.png) |
| Tasks | light | 900px | ![before](header-buttons-one-pattern/before-tasks-light-900.png) | ![after](header-buttons-one-pattern/after-tasks-light-900.png) |
| Tasks | light | 1300px | ![before](header-buttons-one-pattern/before-tasks-light-1300.png) | ![after](header-buttons-one-pattern/after-tasks-light-1300.png) |
| Tasks | dark | 900px | ![before](header-buttons-one-pattern/before-tasks-dark-900.png) | ![after](header-buttons-one-pattern/after-tasks-dark-900.png) |
| Tasks | dark | 1300px | ![before](header-buttons-one-pattern/before-tasks-dark-1300.png) | ![after](header-buttons-one-pattern/after-tasks-dark-1300.png) |
