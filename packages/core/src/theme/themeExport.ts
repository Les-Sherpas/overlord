/**
 * A theme as a file: every token of both schemes, grouped under a header on how to edit it and import it back.
 * `parseThemeYaml` reads the result to the same theme.
 */
import { BUILTIN_THEMES, DEFAULT_THEME_ID, themeDescription } from "./builtins";
import { themeExportText } from "./themeExport.i18n";
import { SCHEMES, THEME_TOKEN_GROUPS, type Theme } from "./themeTokens";

const GROUP_TITLES = {
  accents: "groupAccents",
  borders: "groupBorders",
  status: "groupStatus",
  surfaces: "groupSurfaces",
  // i18n-ignore: a catalogue key
  text: "groupText",
} as const;

/** `theme` as the text of a theme file. */
export function exportThemeYaml(theme: Theme): string {
  const ids = BUILTIN_THEMES.map((t) => t.id).join(", ");
  const out = [
    `# ${themeExportText("header1")}`,
    `# ${themeExportText("header2")}`,
    `# ${themeExportText("header3", { ids })}`,
    `#${themeExportText("header4")}`,
    `# ${themeExportText("header5")}`,
    `#${themeExportText("header6")}`,
    `# ${themeExportText("header7")}`,
    "",
    `name: ${JSON.stringify(theme.name)}`,
  ];
  const description = themeDescription(theme);
  if (description !== undefined) {
    out.push(`description: ${JSON.stringify(description)}`);
  }
  out.push(`base: ${DEFAULT_THEME_ID}`, "tokens:");
  for (const scheme of SCHEMES) {
    out.push(`  ${scheme}:`);
    THEME_TOKEN_GROUPS.forEach((group, index) => {
      if (index > 0) {
        out.push("");
      }
      out.push(`    # ${themeExportText(GROUP_TITLES[group.id])}`);
      for (const token of group.tokens) {
        out.push(`    ${token}: ${JSON.stringify(theme[scheme][token])}`);
      }
    });
    out.push("");
  }
  return `${out.join("\n").trimEnd()}\n`;
}
