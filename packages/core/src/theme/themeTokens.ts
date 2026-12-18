/**
 * The colour tokens a theme sets: the literal colours of the palette in `tokens/colors.ts`, by name and by group. The
 * derived tokens (`nav-*`, `hl-*`, `prose-*`) read these through `var()` and follow a theme without being part of it.
 * `themeTokens.test.ts` holds this list to the palette, so a token added there is a token a theme can set.
 */

export const THEME_TOKEN_GROUPS = [
  {
    id: "surfaces",
    title: "Surfaces: the canvas, the working cards, the chrome and the chat's paper",
    tokens: [
      "background",
      "card",
      "popover",
      "scrim",
      "secondary",
      "muted",
      "surface-3",
      "sidebar",
      "reading",
      "reading-code",
    ],
  },
  {
    id: "text",
    title: "Text: body, secondary and faint ink",
    tokens: [
      "foreground",
      "card-foreground",
      "popover-foreground",
      "secondary-foreground",
      "muted-foreground",
      "subtle-foreground",
      "sidebar-foreground",
    ],
  },
  {
    id: "borders",
    title: "Borders: three weights of rule, a field's edge and the rail's rule",
    tokens: ["border", "border-faint", "border-strong", "input", "field", "sidebar-border"],
  },
  {
    id: "accents",
    title: "Accents: the one cursor colour, its quiet fill, focus rings, selection and chat links",
    tokens: [
      "primary",
      "primary-foreground",
      "accent",
      "accent-foreground",
      "accent-border",
      "ring",
      "sidebar-accent",
      "sidebar-accent-foreground",
      "sidebar-ring",
      "reading-link",
      "selection",
    ],
  },
  {
    id: "status",
    title: "Status tones: each a soft fill, a border, a text colour and (not purple) a swatch",
    tokens: [
      "destructive",
      "danger-soft",
      "danger-border",
      "danger-core",
      "ok",
      "ok-soft",
      "ok-border",
      "ok-core",
      "warn",
      "warn-soft",
      "warn-border",
      "warn-core",
      "info",
      "info-soft",
      "info-border",
      "info-core",
      "purple",
      "purple-soft",
      "purple-border",
    ],
  },
] as const;

export type ThemeToken = (typeof THEME_TOKEN_GROUPS)[number]["tokens"][number];

export const THEME_TOKENS: readonly ThemeToken[] = THEME_TOKEN_GROUPS.flatMap((g) => g.tokens);

const KNOWN = new Set<string>(THEME_TOKENS);

export function isThemeToken(name: string): name is ThemeToken {
  return KNOWN.has(name);
}

/** The two colour schemes the app draws; every theme sets each token once per scheme. */
export const SCHEMES = ["light", "dark"] as const;
export type ThemeScheme = (typeof SCHEMES)[number];

/** One scheme's colours: every token, a colour literal each. */
export type ThemeColours = Readonly<Record<ThemeToken, string>>;

/** A theme as the app uses it: both schemes, complete. */
export type Theme = {
  /** `blue`, `monochrome`, `soft-green`, or the slug of a custom theme's name. */
  readonly id: string;
  readonly name: string;
  readonly description?: string;
  readonly light: ThemeColours;
  readonly dark: ThemeColours;
};
