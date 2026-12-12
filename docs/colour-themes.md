# Colour themes

Overlord draws its colours from a theme. Five are built in; an owner can import more from YAML files. There is no colour editor: a theme is edited in a text editor, imported, and chosen.

Settings › Appearance › **Colour theme** holds one select, and the buttons **Import YAML**, **Export YAML** and **Remove**.

- **Built-in themes:** a built-in cannot be overwritten or removed.
  - `blue`: the default, the look overlord shipped with.
  - `monochrome`: neutral greys, muted status tones.
  - `soft-green`: sage-tinted greys, one soft green accent.
  - `colors`: violet cursor colour, pink and lavender surfaces, a distinct hue per status tone.
  - `warm`: blue's calm layout in sand and cocoa neutrals, with a terracotta cursor colour and amber status tones.
- **Where it is kept:** in this browser (localStorage), like the light/dark choice, Reading and the cats: a phone and a desk may want different looks. The choice applies at once to every open tab and is drawn before the first paint, so a reload does not flash the default.
- **Export** downloads the theme in use, built-in or imported, with every token of both schemes, as `<id>.yaml`.
- **Import** reads a file, checks it, and on success keeps it as an imported theme and switches to it. A file with a problem imports nothing and lists every problem with its line and key. An imported theme whose name matches one already kept asks whether to replace it. At most 12 imported themes are kept.
- **Remove** deletes the selected imported theme; if it was in use the page goes back to `blue`.
- Artifacts (sandboxed pages in the right dock) keep their own palette and do not follow a theme.

## The file

```yaml
name: Dusk                  # required: 1 to 48 characters; the theme's id is its name as a slug (dusk)
description: A purple evening   # optional, up to 280 characters
base: blue                  # optional: blue, monochrome, soft-green, colors or warm; tokens you leave out come from it (default blue)
tokens:                     # required
  light:                    # either section may be left out
    primary: "#6a3fb5"
    ring: "rgb(106 63 181)"
  dark:
    primary: "oklch(0.8 0.12 300)"
    selection: "hsl(300 40% 60% / 0.3)"
```

- The top-level keys are `name`, `description`, `base` and `tokens`; any other key is refused.
- `tokens` has a `light` and a `dark` section, the two schemes the app draws (Settings › the light/dark toggle in the footer). Each maps token names to colours. A token missing from a section is taken from `base`.
- A name that is a built-in's (`Blue`, `monochrome`, `Soft green`, in any case) is refused: an exported built-in must be renamed before it imports.
- Quote hex colours: an unquoted `#` starts a YAML comment, and `primary: #6a3fb5` has no value.

### Colours

A value is a colour literal, nothing else:

- hex: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`;
- `rgb()`, `rgba()`, `hsl()`, `hsla()` or `oklch()` over plain numbers (`%` and `deg` allowed), 3 or 4 of them, comma, space or slash separated.

Keywords (`red`), `var()`, `url()`, `calc()`, `color-mix()`, comments and any text with `;`, `{`, `}`, quotes or a backslash are refused, as is a value over 64 characters. The file is parsed as plain data (YAML 1.2 failsafe: every value a string; no tags, anchors, aliases or duplicate keys; one document; at most 16 384 characters) and its text never becomes CSS: the app writes each validated value to the custom property of a known token itself, on the page's root element.

### Tokens

The 52 tokens of the palette (`packages/core/src/tokens/colors.ts`), in the groups the export uses. Derived colours (`nav-*` for the chat navigator, `hl-*` for syntax highlighting, `prose-*`) read these through `var()` and follow a theme without being part of it. Shadows, radii, type and motion are not themes.

| Group | Tokens |
|---|---|
| Surfaces | `background`, `card`, `popover`, `secondary`, `muted`, `surface-3`, `sidebar`, `reading`, `reading-code` |
| Text | `foreground`, `card-foreground`, `popover-foreground`, `secondary-foreground`, `muted-foreground`, `subtle-foreground`, `sidebar-foreground` |
| Borders | `border`, `border-faint`, `border-strong`, `input`, `field`, `sidebar-border` |
| Accents | `primary`, `primary-foreground`, `accent`, `accent-foreground`, `accent-border`, `ring`, `sidebar-accent`, `sidebar-accent-foreground`, `sidebar-ring`, `reading-link`, `selection` |
| Status | `destructive`, `danger-soft`, `danger-border`, `danger-core`, `ok`, `ok-soft`, `ok-border`, `ok-core`, `warn`, `warn-soft`, `warn-border`, `warn-core`, `info`, `info-soft`, `info-border`, `info-core`, `purple`, `purple-soft`, `purple-border` |

What each is for is in `DESIGN.md` (Colors). A custom theme is not checked for contrast; the built-in themes are (below).

### A complete file

This is the export of the default theme, renamed: every token of both schemes.

```yaml
# An Overlord colour theme. Edit the colours, then import this file in Settings > Appearance.
# - name: shown in the theme select. A built-in's name is taken: change it, or the import is refused.
# - base: the built-in theme (blue, monochrome, soft-green, colors, warm) a token left out is taken from.
#   Delete the tokens you do not change and keep only the ones you do.
# - Colours are hex (#rgb, #rgba, #rrggbb, #rrggbbaa) or rgb(), hsl() or oklch() literals, in quotes:
#   an unquoted # starts a YAML comment. Nothing else (var(), url(), calc()) is accepted.
# - light and dark are the two schemes; both are drawn from the same token names.

name: "Blue copy"
description: "The default theme, as a starting point."
base: blue
tokens:
  light:
    # Surfaces: the canvas, the working cards, the chrome and the chat's paper
    background: "rgb(233 235 239)"
    card: "rgb(249 250 251)"
    popover: "rgb(252 252 253)"
    secondary: "rgb(226 229 234)"
    muted: "rgb(226 229 234)"
    surface-3: "rgb(216 220 227)"
    sidebar: "rgb(240 242 245)"
    reading: "rgb(251 251 252)"
    reading-code: "rgb(236 238 242)"

    # Text: body, secondary and faint ink
    foreground: "rgb(22 26 33)"
    card-foreground: "rgb(22 26 33)"
    popover-foreground: "rgb(22 26 33)"
    secondary-foreground: "rgb(22 26 33)"
    muted-foreground: "rgb(70 78 90)"
    subtle-foreground: "rgb(94 103 115)"
    sidebar-foreground: "rgb(70 78 90)"

    # Borders: three weights of rule, a field's edge and the rail's rule
    border: "rgb(200 205 213)"
    border-faint: "rgb(222 226 231)"
    border-strong: "rgb(165 172 183)"
    input: "rgb(200 205 213)"
    field: "rgb(120 130 144)"
    sidebar-border: "rgb(200 205 213)"

    # Accents: the one cursor colour, its quiet fill, focus rings, selection and chat links
    primary: "rgb(10 110 125)"
    primary-foreground: "rgb(255 255 255)"
    accent: "rgb(214 232 236)"
    accent-foreground: "rgb(8 88 102)"
    accent-border: "rgb(160 200 208)"
    ring: "rgb(10 110 125)"
    sidebar-accent: "rgb(214 232 236)"
    sidebar-accent-foreground: "rgb(8 88 102)"
    sidebar-ring: "rgb(10 110 125)"
    reading-link: "rgb(8 88 102)"
    selection: "rgb(10 110 125 / 0.2)"

    # Status tones: each a soft fill, a border, a text colour and (not purple) a swatch
    destructive: "rgb(168 40 52)"
    danger-soft: "rgb(250 228 230)"
    danger-border: "rgb(232 176 182)"
    danger-core: "rgb(205 70 82)"
    ok: "rgb(30 110 50)"
    ok-soft: "rgb(222 241 226)"
    ok-border: "rgb(160 208 170)"
    ok-core: "rgb(52 160 80)"
    warn: "rgb(133 85 0)"
    warn-soft: "rgb(250 238 210)"
    warn-border: "rgb(228 202 140)"
    warn-core: "rgb(206 140 20)"
    info: "rgb(30 90 170)"
    info-soft: "rgb(222 235 252)"
    info-border: "rgb(170 198 238)"
    info-core: "rgb(64 130 220)"
    purple: "rgb(110 64 170)"
    purple-soft: "rgb(238 230 250)"
    purple-border: "rgb(210 192 238)"

  dark:
    # Surfaces: the canvas, the working cards, the chrome and the chat's paper
    background: "rgb(14 16 20)"
    card: "rgb(26 29 36)"
    popover: "rgb(30 34 42)"
    secondary: "rgb(34 38 46)"
    muted: "rgb(34 38 46)"
    surface-3: "rgb(44 49 58)"
    sidebar: "rgb(18 20 25)"
    reading: "rgb(14 16 20)"
    reading-code: "rgb(26 29 36)"

    # Text: body, secondary and faint ink
    foreground: "rgb(212 217 225)"
    card-foreground: "rgb(212 217 225)"
    popover-foreground: "rgb(212 217 225)"
    secondary-foreground: "rgb(212 217 225)"
    muted-foreground: "rgb(152 160 173)"
    subtle-foreground: "rgb(125 134 148)"
    sidebar-foreground: "rgb(152 160 173)"

    # Borders: three weights of rule, a field's edge and the rail's rule
    border: "rgb(44 49 58)"
    border-faint: "rgb(32 36 43)"
    border-strong: "rgb(66 73 86)"
    input: "rgb(44 49 58)"
    field: "rgb(110 120 135)"
    sidebar-border: "rgb(36 40 48)"

    # Accents: the one cursor colour, its quiet fill, focus rings, selection and chat links
    primary: "rgb(94 202 216)"
    primary-foreground: "rgb(8 20 24)"
    accent: "rgb(22 50 58)"
    accent-foreground: "rgb(120 214 226)"
    accent-border: "rgb(40 90 102)"
    ring: "rgb(94 202 216)"
    sidebar-accent: "rgb(22 50 58)"
    sidebar-accent-foreground: "rgb(120 214 226)"
    sidebar-ring: "rgb(94 202 216)"
    reading-link: "rgb(150 218 230)"
    selection: "rgb(94 202 216 / 0.24)"

    # Status tones: each a soft fill, a border, a text colour and (not purple) a swatch
    destructive: "rgb(244 135 140)"
    danger-soft: "rgb(56 28 32)"
    danger-border: "rgb(100 48 54)"
    danger-core: "rgb(232 96 104)"
    ok: "rgb(138 214 144)"
    ok-soft: "rgb(24 46 30)"
    ok-border: "rgb(48 90 58)"
    ok-core: "rgb(110 200 120)"
    warn: "rgb(236 196 110)"
    warn-soft: "rgb(52 42 20)"
    warn-border: "rgb(100 80 36)"
    warn-core: "rgb(232 184 80)"
    info: "rgb(130 178 250)"
    info-soft: "rgb(24 38 64)"
    info-border: "rgb(50 76 120)"
    info-core: "rgb(100 156 240)"
    purple: "rgb(204 168 244)"
    purple-soft: "rgb(42 30 62)"
    purple-border: "rgb(80 60 116)"

```

## Contrast of the built-in themes

`bun run scripts/theme-contrast.ts` in `web/` prints, for each theme and scheme, the lowest text ratio (WCAG 2.2 1.4.3, 4.5:1) and the lowest UI ratio (1.4.11, 3:1) over the pairs in `packages/core/src/theme/themeContrast.ts` (text and accents on the surfaces they are drawn on, status tones on their soft fills, field edges and rings, `-core` swatches). `themeContrast.test.ts` holds `monochrome`, `soft-green`, `colors` and `warm` to every pair. `blue` is not changed by this feature and misses four pairs, pinned in the test: `ok-core` and `warn-core` on `background` and `warn-core` on `card` in light (the swatches are for dots and bars, never text), and `subtle-foreground` on `popover` in dark (4.33).
