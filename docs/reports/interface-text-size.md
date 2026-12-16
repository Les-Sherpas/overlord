# Interface text size

Settings → Reading gains **Interface text size** (XS S M L XL, default M) under the renamed **Chat text size**. It scales the text of everything outside the chat (navigation, cards, settings, the dashboard), is kept in this browser with the rest of Reading (`overlord-reading`, field `ui`), and leaves the chat at its own size.

## How

- `--type-scale` is now `calc(1.15 * var(--ui-text-scale, 1))`; every `text-*` utility and literal interface size already read it.
- The chat's sizes, floors and steps read a new `--chat-type-scale` (1.15), so the interface size never reaches the chat.
- `data-reading-ui` on `<html>` sets `--ui-text-scale` to 0.875 / 0.9375 / 1.125 / 1.25 (the chat steps' ratios to M); M draws no attribute.
- `web/scripts/composer-type.ts` (CI's `web-chat-room`) now checks every interface size too: the reply keeps its step size and the page title is its M size times the step.

Left at their design size: table column widths, the usage chart's labels, the terminal.

## Screenshots (Storybook fixtures, 1440×900 except Reading at 900×700)

| | XS | M | XL |
|---|---|---|---|
| Reading | ![](interface-text-size/reading-xs.png) | ![](interface-text-size/reading-m.png) | ![](interface-text-size/reading-xl.png) |
| Home (chat unchanged) | ![](interface-text-size/home-xs.png) | ![](interface-text-size/home-m.png) | ![](interface-text-size/home-xl.png) |
| Dashboard | ![](interface-text-size/dashboard-xs.png) | ![](interface-text-size/dashboard-m.png) | ![](interface-text-size/dashboard-xl.png) |
| Tasks | ![](interface-text-size/tickets-xs.png) | ![](interface-text-size/tickets-m.png) | ![](interface-text-size/tickets-xl.png) |
