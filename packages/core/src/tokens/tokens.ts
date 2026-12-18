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
  spacingUnit,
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
      comment: `One outer height, border included, for every control in a header bar (page header, panel and dialog headers,
the toolbars in them): 32px, a finger's 44px on a touch screen. Utilities: \`h-header-control\`,
\`size-header-control\`.`,
      values: { "header-control-h": headerControlHeight.fine },
    },
    {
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
        spacing: spacingUnit,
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
    {
      comment:
        "Letter spacing: `caps` and `caps-tight` for uppercase labels, `title` and `title-tight` for headings.",
      values: {
        "tracking-caps": "0.08em",
        "tracking-caps-tight": "0.025em",
        "tracking-title": "-0.01em",
        "tracking-title-tight": "-0.005em",
      },
    },
    {
      comment:
        "Line lengths: `max-w-measure` for running prose, `max-w-measure-note` for a settings row's description, `max-w-measure-hint` for the hint under a control.",
      values: {
        "container-measure": "65ch",
        "container-measure-note": "40rem",
        "container-measure-hint": "32rem",
      },
    },
    {
      comment:
        "A ticket's history: its entry glyph's column (`size-history-glyph`), and the panel width under which its time column folds into the meta line (`@max-history-narrow`).",
      values: {
        "spacing-history-glyph": "22px",
        "container-history-narrow": "380px",
      },
    },
    { values: scale("shadow", shadowScale, (name) => `var(--${name})`) },
    {
      comment:
        "The current item's bar (`active-bar` on a rail item's left, `active-bar-top` on a phone tab's top), a row's tone bar (`bar-danger`, `bar-warn`, `bar-info`), the rail's edge, and a chip's halo (`--chip-fill` then `--chip-edge`, set by `chipTone`).",
      values: {
        "shadow-active-bar": "inset 2px 0 0 var(--primary)",
        "shadow-active-bar-top": "inset 0 2px 0 var(--primary)",
        "shadow-bar-danger": "inset 2px 0 0 var(--danger-core)",
        "shadow-bar-warn": "inset 2px 0 0 var(--warn-core)",
        "shadow-bar-info": "inset 2px 0 0 var(--info-core)",
        "shadow-chip-halo": "0 0 0 2px var(--chip-fill), 0 0 0 3px var(--chip-edge)",
        "shadow-sidebar-edge": "0 0 0 1px var(--sidebar-border)",
        "shadow-sidebar-edge-hover": "0 0 0 1px var(--sidebar-accent)",
      },
    },
    {
      comment: "The sign-in card hangs from a fixed offset under the top of the screen (`Gate`).",
      values: {
        "spacing-gate-top": "12svh",
        "spacing-gate-top-sm": "18svh",
        "container-dialog": "30rem",
      },
    },
    {
      comment:
        "The composer's bar as it narrows (`@max-composer-tight`: the chips drop their chevrons and padding; `@max-composer-narrow`: the lines under it drop their secondary words).",
      values: {
        "container-composer-tight": "495px",
        "container-composer-narrow": "540px",
      },
    },
    {
      values: {
        "ease-out": cubic(MOTION_EASE),
        "ease-move": cubic(MOTION_EASE_MOVE),
      },
    },
  ],
};
