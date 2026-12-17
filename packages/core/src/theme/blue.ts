import { darkColors, lightColors } from "../tokens/colors";
import type { TokenGroup } from "../tokens/declaration";
import { isColourLiteral } from "./colour";
import { isThemeToken, THEME_TOKENS, type Theme, type ThemeColours } from "./themeTokens";

function literalsOf(groups: readonly TokenGroup[]): Record<string, string> {
  const named: Record<string, string> = {};
  for (const group of groups) {
    for (const [name, value] of Object.entries(group.values)) {
      if (isThemeToken(name) && isColourLiteral(value)) {
        named[name] = value;
      }
    }
  }
  return named;
}

function complete(values: Record<string, string>, what: string): ThemeColours {
  const missing = THEME_TOKENS.filter((token) => values[token] === undefined);
  if (missing.length > 0) {
    throw new Error(`${what} does not set ${missing.join(", ")}`);
  }
  return values as ThemeColours;
}

/**
 * The look the app shipped with: the palette in `tokens/colors.ts`, the one source of both this theme and `tokens.css`.
 * The dark palette names every token the light one does; a token it left out would keep its light value.
 */
export const blue: Theme = {
  // i18n-ignore: names the palette in a developer error thrown at load
  dark: complete({ ...literalsOf(lightColors), ...literalsOf(darkColors) }, "the dark palette"),
  id: "blue",
  // i18n-ignore: names the palette in a developer error thrown at load
  light: complete(literalsOf(lightColors), "the light palette"),
  // i18n-ignore: identity of the theme file; shown through themeName
  name: "Blue",
};
