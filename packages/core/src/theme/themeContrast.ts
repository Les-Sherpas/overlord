/**
 * The contrast a built-in theme holds, per WCAG 2.2: 4.5:1 for text (1.4.3) and 3:1 for the parts of a control and a
 * graphic (1.4.11). Each pair is a text or UI colour and the surfaces it is drawn on in the app. Measured on opaque
 * colours, so a token with alpha (`selection`) is left out. `web/scripts/theme-contrast.ts` prints the table.
 */
import { contrastRatio, rgbaOf } from "./colour";
import type { Theme, ThemeScheme, ThemeToken } from "./themeTokens";

export type ContrastRule = {
  readonly foreground: ThemeToken;
  readonly background: ThemeToken;
  readonly minimum: 3 | 4.5;
};

function rules(
  minimum: 3 | 4.5,
  foregrounds: readonly ThemeToken[],
  backgrounds: readonly ThemeToken[],
): ContrastRule[] {
  return foregrounds.flatMap((foreground) =>
    backgrounds.map((background) => ({ background, foreground, minimum })),
  );
}

const CANVAS: readonly ThemeToken[] = ["background", "card", "popover", "sidebar", "reading"];

export const CONTRAST_RULES: readonly ContrastRule[] = [
  ...rules(4.5, ["foreground", "muted-foreground", "subtle-foreground"], CANVAS),
  ...rules(4.5, ["foreground", "muted-foreground"], ["muted", "secondary", "reading-code"]),
  ...rules(4.5, ["card-foreground"], ["card"]),
  ...rules(4.5, ["popover-foreground"], ["popover"]),
  ...rules(4.5, ["secondary-foreground"], ["secondary"]),
  ...rules(4.5, ["sidebar-foreground"], ["sidebar"]),
  ...rules(4.5, ["primary-foreground"], ["primary"]),
  ...rules(4.5, ["accent-foreground"], ["accent"]),
  ...rules(4.5, ["sidebar-accent-foreground"], ["sidebar-accent"]),
  ...rules(4.5, ["primary"], ["background", "card"]),
  ...rules(4.5, ["reading-link"], ["reading", "reading-code"]),
  ...rules(4.5, ["destructive", "ok", "warn", "info", "purple"], ["background", "card", "reading"]),
  ...rules(4.5, ["destructive"], ["danger-soft"]),
  ...rules(4.5, ["ok"], ["ok-soft"]),
  ...rules(4.5, ["warn"], ["warn-soft"]),
  ...rules(4.5, ["info"], ["info-soft"]),
  ...rules(4.5, ["purple"], ["purple-soft"]),
  ...rules(3, ["field", "ring"], ["card", "background"]),
  ...rules(3, ["sidebar-ring"], ["sidebar"]),
  ...rules(3, ["danger-core", "ok-core", "warn-core", "info-core"], ["background", "card"]),
];

export type ContrastResult = ContrastRule & {
  readonly scheme: ThemeScheme;
  readonly ratio: number;
  readonly passes: boolean;
};

/** Every rule measured on both schemes of `theme`; a colour that is not hex or `rgb()` cannot be measured and throws. */
export function measureContrast(theme: Theme): ContrastResult[] {
  return (["light", "dark"] as const).flatMap((scheme) =>
    CONTRAST_RULES.map((rule) => {
      const fg = rgbaOf(theme[scheme][rule.foreground]);
      const bg = rgbaOf(theme[scheme][rule.background]);
      if (fg === null || bg === null) {
        throw new Error(
          `${theme.id} ${scheme}: ${rule.foreground} on ${rule.background} is not a hex or rgb() colour`,
        );
      }
      const ratio = contrastRatio(fg.rgb, bg.rgb);
      return { ...rule, passes: ratio >= rule.minimum, ratio, scheme };
    }),
  );
}
