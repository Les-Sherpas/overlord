# Fonts 15% larger, composer = chat

Every font size renders at 1.15x its design size (`--type-scale`, `TYPE_SCALE` in `packages/core/src/tokens/typography.ts`), and the composer reads the chat's own `--chat-text` on every screen.

## Why the composer differed

- On a touch screen `--composer-text` was `max(1rem, var(--chat-text))`: 16px on a phone against 11.7-16.7px chat text.
- The composer had no `font-size-adjust`; the chat had the reading face's x-height (0.5 / 0.53).
- Fix: one token. `COMPOSER_TEXT` is `composer-face text-(length:--chat-text)`; `--composer-text` is gone. iOS's zoom on focus is stopped by `maximum-scale=1` on iOS (`lib/iosFocusZoom.ts`), not by a size floor.

## Sizes found outside the tokens

- Tailwind scale `text-xs..9xl`, `text-sm`, `text-2xs`: now token data (`textScale`), all `calc(<rem> * var(--type-scale))`.
- `--chat-size` and the xs/s/l/xl steps, `--chat-meta`/`--chat-micro` floors: scaled.
- 21 files with `text-[11px]`, `[0.6875rem]`, `[13px]`, `[0.8125rem]` moved to `text-(length:--text-2xs|--text-sm)`; `12.5px`, `11.5px`, `0.8rem`, `0.625rem` scaled in place.
- Usage forecast SVG labels (10px) and the xterm terminal (13px): scaled by `TYPE_SCALE`.
- Table column widths (`features/table/columnScale.ts`) and the container-query breakpoints of the composer, model chip, event lines, ticket history: scaled so what fitted still fits.
- The idle key legend under the composer drops `@ files`, `$`, `%` before the sentence on its left is cut.
- Left alone: `em`-based sizes (follow their parent), spacing, icons, control heights.

## Screenshots (home story, default reading size)

| | before | after |
|---|---|---|
| 390 | ![](fonts-plus-15/before-390.png) | ![](fonts-plus-15/after-390.png) |
| 1024 | ![](fonts-plus-15/before-1024.png) | ![](fonts-plus-15/after-1024.png) |
| 1440 | ![](fonts-plus-15/before-1440.png) | ![](fonts-plus-15/after-1440.png) |
