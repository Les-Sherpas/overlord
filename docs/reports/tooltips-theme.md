# Panel tooltips follow the theme

Bug: the hover tooltip on a PR chip (Tasks page) was a light-grey box with dark text on a dark page (`bg-foreground text-background`, no border, no wrap control).

Before / after, Storybook `Pages/Sessions/TicketsPage` `EveryPrState`, synthetic data:

| | before | after |
|---|---|---|
| dark | ![](tooltips-theme/before-dark.png) | ![](tooltips-theme/after-dark.png) |
| light | ![](tooltips-theme/before-light.png) | ![](tooltips-theme/after-light.png) |

## Tooltip implementations found in `web/src`

- `components/atoms/Tooltip.tsx`: Base UI tooltip, foreground-on-background colours (the bug). Used by ~20 files.
- `features/chat/ChipTip.tsx`: hand-made `role="tooltip"` div, same colours.
- `features/inbox/Tip.tsx`: wrapper with a 1 s delay over the shared tooltip.
- ~180 native `title=` attributes on DOM elements, `Button`, `Badge`, `StatusDot`, `Age`, icons, links.

## Now

One component, `components/atoms/Tooltip.tsx`: `Tip` (`slow`, `hidden`, `side`), the parts, and `TooltipAt` (replaces ChipTip). Bubble: `bg-popover text-popover-foreground`, `border-border`, `rounded-md`, `shadow-md`, `text-xs`, UI mono face, arrow, max width 20rem capped to the viewport with wrapping, `z-overlay` (`z-pane-popover` for `TooltipAt`). Only tokens, so every colour theme applies.

`Button`, `Badge`, `StatusDot` and `Age` take `title` as the tooltip; other elements are wrapped in `Tip`. An icon-only `Button` with `title` and no `aria-label` takes the title as its name.

Native `title` kept: iframes only (an accessible name, not a tooltip). Truncated cells use `Tip` too (same hover behaviour, themed).

Guard: `components/atoms/tooltipGuard.test.ts`.
