import { colorAliases } from "./colorAliases";
import { darkColors, lightColors } from "./colors";
import type { TokenGroup } from "./declaration";
import { layers } from "./layers";
import {
  cssSeconds,
  cubic,
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_S,
  MOTION_SLOW_S,
} from "./motion";
import { darkElevations, lightElevations, shadowScale } from "./shadows";
import {
  baseRadius,
  headerControlHeight,
  radiusScale,
  railGap,
  railInset,
  railItemHeight,
  railLabelHeight,
} from "./spacing";
import {
  fontMono,
  fontSans,
  readingDefaults,
  scaledRem,
  TYPE_SCALE,
  textScale,
} from "./typography";

/** Every design token, grouped by the CSS block it is declared in. */
export type Tokens = {
  /** Theme variables the utility layer reads (`@theme inline`): scales and the aliases of the palette. */
  readonly theme: readonly TokenGroup[];
  /** The light palette and the scales that do not change with the theme (`:root`). */
  readonly light: readonly TokenGroup[];
  /** What the dark theme swaps (`.dark`). */
  readonly dark: readonly TokenGroup[];
  /** What a touch screen changes (`@media (pointer: coarse)`, `:root`). */
  readonly coarse: readonly TokenGroup[];
};

function scale<V>(
  prefix: string,
  entries: Readonly<Record<string, V>>,
  value: (v: V) => string,
): Record<string, string> {
  return Object.fromEntries(Object.entries(entries).map(([k, v]) => [`${prefix}-${k}`, value(v)]));
}

export const tokens: Tokens = {
  coarse: [
    {
      values: {
        "header-control-h": headerControlHeight.coarse,
        "rail-item-h": railItemHeight.coarse,
      },
    },
  ],
  dark: [...darkColors, darkElevations],
  light: [
    {
      // i18n-ignore: comment in the generated tokens.css
      comment: `The rail's rhythm (DESIGN.md, Navigation): an item 32px tall in both modes, 44px on a touch screen, 4px apart
— across a group boundary as inside one, and from the head to the first item — and a group's label a 24px separator band,
closed away folded. The icon rail is one item wide plus two insets. Utilities: \`gap-rail\`, \`py-rail\`, \`px-rail-inset\`,
\`h-rail-item\`, \`h-rail-label\`.`,
      values: {
        "rail-gap": railGap,
        "rail-inset": railInset,
        "rail-item-h": railItemHeight.fine,
        "rail-label-h": railLabelHeight,
      },
    },
    { values: { radius: baseRadius } },
    {
      // i18n-ignore: comment in the generated tokens.css
      comment: `What every font size is multiplied by (\`tokens/typography.ts\`, \`TYPE_SCALE\`). \`--type-scale\`, read by the
text scale and the interface's literal sizes, includes Settings → Reading's interface text size (\`--ui-text-scale\`,
\`index.css\`); \`--chat-type-scale\`, read by the chat's sizes, floors and Reading steps, does not, so the chat
follows its own text size alone. Spacing, icons and control heights read neither.`,
      values: {
        "chat-type-scale": String(TYPE_SCALE),
        "type-scale": `calc(${TYPE_SCALE} * var(--ui-text-scale, 1))`,
      },
    },
    {
      // i18n-ignore: comment in the generated tokens.css
      comment: `One outer height, border included, for every control in a header bar (page header, panel and dialog headers,
the toolbars in them): 32px, a finger's 44px on a touch screen. Utilities: \`h-header-control\`,
\`size-header-control\`.`,
      values: { "header-control-h": headerControlHeight.fine },
    },
    {
      // i18n-ignore: comment in the generated tokens.css
      comment: `The house motion. \`--motion-duration\` is a routine change (a fold, a panel coming in), \`--motion-fast\` an exit,
\`--motion-slow\` layout travel (the rail folding); \`--ease-out\` is the easing of what arrives, \`--ease-move\` of what
travels or resizes. \`tokens/motion.ts\` holds the same values for Motion's components.`,
      values: {
        "motion-fast": cssSeconds(MOTION_FAST_S),
        "motion-duration": cssSeconds(MOTION_DURATION_S),
        "motion-slow": cssSeconds(MOTION_SLOW_S),
      },
    },
    {
      // i18n-ignore: comment in the generated tokens.css
      comment: `The layer scale (DESIGN.md, Layers): in-pane floats and sticky heads, popovers anchored in a pane and clipped to it,
the shell's own floats, then portaled overlays. A component's inner layers stay local (\`z-[1]\`, \`z-[2]\`) inside its
own stacking context. Utilities: \`z-float\`, \`z-pane-popover\`, \`z-chrome\`, \`z-overlay\`.`,
      values: scale("z", layers, String),
    },
    ...lightColors,
    lightElevations,
    readingDefaults,
  ],
  theme: [
    {
      values: {
        "font-heading": "var(--font-sans)",
        "font-sans": fontSans,
        "font-mono": fontMono,
        ...Object.fromEntries(
          Object.entries(textScale).flatMap(([step, { rem, lineHeight }]) => [
            [`text-${step}`, scaledRem(rem)],
            [`text-${step}--line-height`, lineHeight],
          ]),
        ),
        "spacing-header-control": "var(--header-control-h)",
        "spacing-rail": "var(--rail-gap)",
        "spacing-rail-inset": "var(--rail-inset)",
        "spacing-rail-item": "var(--rail-item-h)",
        "spacing-rail-label": "var(--rail-label-h)",
      },
    },
    { values: scale("color", colorAliases, (name) => `var(--${name})`) },
    {
      values: scale("radius", radiusScale, (m) =>
        m === 1 ? "var(--radius)" : `calc(var(--radius) * ${m})`,
      ),
    },
    { values: scale("shadow", shadowScale, (name) => `var(--${name})`) },
    {
      values: {
        "ease-out": cubic(MOTION_EASE),
        "ease-move": cubic(MOTION_EASE_MOVE),
      },
    },
  ],
};
