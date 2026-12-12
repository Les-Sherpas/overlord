# Colors and Warm colour themes

Two built-in themes join `blue` (default), `monochrome` and `soft-green`, through the existing theme table (`packages/core/src/theme/builtins.ts`) and the unchanged 52-token schema. Blue and the other built-ins are untouched.

- **Colors**: violet cursor colour, lavender canvas, pink-tinted sidebar and accent fills, a distinct hue per status tone (crimson, emerald, amber, azure, orchid), teal chat links.
- **Warm**: blue's calm layout with sand and cocoa neutrals, a terracotta cursor colour and warm-leaning status tones (olive green, amber, rose).

## Contrast (`bun run scripts/theme-contrast.ts` in `web/`, 65 pairs per scheme; text 4.5:1, UI 3:1)

| Theme | Scheme | Lowest text | Lowest UI |
| --- | --- | --- | --- |
| colors | light | 4.92 (ok on ok-soft) | 3.62 (danger-core on background) |
| colors | dark | 4.93 (subtle-foreground on popover) | 4.14 (field on card) |
| warm | light | 4.89 (primary on background) | 3.48 (ok-core on background) |
| warm | dark | 5.03 (subtle-foreground on popover) | 3.47 (field on card) |

No misses, nothing pinned. `themeContrast.test.ts` holds both to every pair.

## Screenshots (Storybook, light, dark and a 390 px viewport)

_Screenshots for this report stay in the repository's private archive._
