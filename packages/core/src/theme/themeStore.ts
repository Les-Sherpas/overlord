/**
 * The colour theme setting: which theme is active and the custom themes an owner imported, as the browser keeps them
 * (localStorage, like the light/dark choice, the Reading setting and the cats: a phone and a desk may want different
 * looks). This is the model: stored forms, the rules for importing and removing, and the custom properties a theme draws
 * as. Where the strings live and how the properties are set on the page is the app's.
 *
 * What is read back from storage is checked again with the same rules as an imported file, so a value written by hand
 * or by another version never reaches a custom property unless it is a colour literal of a known token.
 */
import { z } from "zod";
import { builtinTheme, DEFAULT_THEME_ID } from "./builtins";
import { isColourLiteral } from "./colour";
import { THEME_TOKENS, type Theme, type ThemeColours, type ThemeScheme } from "./themeTokens";
import { themeIdOf } from "./themeYaml";

export const ACTIVE_THEME_KEY = "overlord-colour-theme";
export const CUSTOM_THEMES_KEY = "overlord-colour-themes";
/** The active theme's custom properties, kept for `public/theme.js`, which draws them before the app's code runs. */
export const APPLIED_THEME_KEY = "overlord-colour-theme-applied";

export const MAX_CUSTOM_THEMES = 12;

const colours = z.record(z.string(), z.string());
const storedTheme = z.object({
  dark: colours,
  description: z.string().optional(),
  id: z.string(),
  light: colours,
  name: z.string(),
});

function completeColours(values: Readonly<Record<string, string>>): ThemeColours | null {
  const ok = THEME_TOKENS.every((token) => {
    const value = values[token];
    return value !== undefined && isColourLiteral(value);
  });
  return ok ? (values as ThemeColours) : null;
}

/** The custom themes a stored string holds: each one that is whole and valid, the rest dropped. */
export function parseCustomThemes(raw: string | null): readonly Theme[] {
  if (raw === null) {
    return [];
  }
  let list: unknown;
  try {
    list = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(list)) {
    return [];
  }
  const themes: Theme[] = [];
  for (const item of list) {
    const parsed = storedTheme.safeParse(item);
    if (!parsed.success) {
      continue;
    }
    const { id, name, description, light, dark } = parsed.data;
    const lightColours = completeColours(light);
    const darkColours = completeColours(dark);
    const unique = !themes.some((t) => t.id === id);
    if (
      lightColours !== null &&
      darkColours !== null &&
      id === themeIdOf(name) &&
      builtinTheme(id) === undefined &&
      unique &&
      themes.length < MAX_CUSTOM_THEMES
    ) {
      themes.push({
        dark: darkColours,
        ...(description === undefined ? {} : { description }),
        id,
        light: lightColours,
        name,
      });
    }
  }
  return themes;
}

export function serialiseCustomThemes(themes: readonly Theme[]): string | null {
  return themes.length === 0 ? null : JSON.stringify(themes);
}

/** The theme with this id among the built-ins and `customs`; the default for an id that names none. */
export function resolveTheme(id: string | null, customs: readonly Theme[]): Theme {
  const found = id === null ? undefined : (builtinTheme(id) ?? customs.find((t) => t.id === id));
  const fallback = builtinTheme(DEFAULT_THEME_ID);
  if (found !== undefined) {
    return found;
  }
  if (fallback === undefined) {
    throw new Error(`the default theme ${DEFAULT_THEME_ID} is not built in`);
  }
  return fallback;
}

/** Whether importing `theme` replaces a custom theme of the same name. */
export function replacesCustom(customs: readonly Theme[], theme: Theme): boolean {
  return customs.some((t) => t.id === theme.id);
}

/** `customs` with `theme` added, or in the place of the one of its name; null when the limit is reached. */
export function customsWith(customs: readonly Theme[], theme: Theme): readonly Theme[] | null {
  if (replacesCustom(customs, theme)) {
    return customs.map((t) => (t.id === theme.id ? theme : t));
  }
  return customs.length >= MAX_CUSTOM_THEMES ? null : [...customs, theme];
}

export function customsWithout(customs: readonly Theme[], id: string): readonly Theme[] {
  return customs.filter((t) => t.id !== id);
}

/** The custom properties a theme draws in one scheme, `--background` and so on, each value a colour literal. */
export function themeProperties(theme: Theme, scheme: ThemeScheme): [string, string][] {
  return THEME_TOKENS.map((token) => {
    const value = theme[scheme][token];
    if (!isColourLiteral(value)) {
      throw new Error(
        `theme ${theme.id}: ${token} is not a colour literal: ${JSON.stringify(value)}`,
      );
    }
    return [`--${token}`, value.trim()];
  });
}

/**
 * What `public/theme.js` reads to draw the active theme before the first paint: both schemes' properties, or null for
 * the default theme, which is the stylesheet as built and draws nothing.
 */
export function appliedThemeCache(theme: Theme): string | null {
  if (theme.id === DEFAULT_THEME_ID) {
    return null;
  }
  return JSON.stringify({
    dark: Object.fromEntries(themeProperties(theme, "dark")),
    light: Object.fromEntries(themeProperties(theme, "light")),
  });
}
