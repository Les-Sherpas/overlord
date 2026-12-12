/**
 * A theme as a file: every token of both schemes, grouped under a header on how to edit it and import it back.
 * `parseThemeYaml` reads the result to the same theme.
 */
import { BUILTIN_THEMES, DEFAULT_THEME_ID } from "./builtins";
import { SCHEMES, THEME_TOKEN_GROUPS, type Theme } from "./themeTokens";

/** `theme` as the text of a theme file. */
export function exportThemeYaml(theme: Theme): string {
  const out = [
    "# An Overlord colour theme. Edit the colours, then import this file in Settings > Appearance.",
    "# - name: shown in the theme select. A built-in's name is taken: change it, or the import is refused.",
    `# - base: the built-in theme (${BUILTIN_THEMES.map((t) => t.id).join(", ")}) a token left out is taken from.`,
    "#   Delete the tokens you do not change and keep only the ones you do.",
    "# - Colours are hex (#rgb, #rgba, #rrggbb, #rrggbbaa) or rgb(), hsl() or oklch() literals, in quotes:",
    "#   an unquoted # starts a YAML comment. Nothing else (var(), url(), calc()) is accepted.",
    "# - light and dark are the two schemes; both are drawn from the same token names.",
    "",
    `name: ${JSON.stringify(theme.name)}`,
  ];
  if (theme.description !== undefined) {
    out.push(`description: ${JSON.stringify(theme.description)}`);
  }
  out.push(`base: ${DEFAULT_THEME_ID}`, "tokens:");
  for (const scheme of SCHEMES) {
    out.push(`  ${scheme}:`);
    THEME_TOKEN_GROUPS.forEach((group, index) => {
      if (index > 0) {
        out.push("");
      }
      out.push(`    # ${group.title}`);
      for (const token of group.tokens) {
        out.push(`    ${token}: ${JSON.stringify(theme[scheme][token])}`);
      }
    });
    out.push("");
  }
  return `${out.join("\n").trimEnd()}\n`;
}
