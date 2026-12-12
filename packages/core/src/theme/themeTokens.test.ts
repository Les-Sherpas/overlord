import { describe, expect, it } from "vitest";
import { darkColors, lightColors } from "../tokens/colors";
import { renderTokensCss } from "../tokens/css";
import { tokens } from "../tokens/tokens";
import { blue } from "./blue";
import { isColourLiteral } from "./colour";
import { THEME_TOKENS } from "./themeTokens";

function literals(groups: readonly { values: Readonly<Record<string, string>> }[]): string[] {
  return groups
    .flatMap((g) => Object.entries(g.values))
    .filter(([, v]) => isColourLiteral(v))
    .map(([k]) => k);
}

describe("THEME_TOKENS", () => {
  it("is every literal colour of the palette, in both schemes, once", () => {
    expect([...THEME_TOKENS].sort()).toEqual([...new Set(literals(lightColors))].sort());
    expect([...THEME_TOKENS].sort()).toEqual([...new Set(literals(darkColors))].sort());
    expect(new Set(THEME_TOKENS).size).toBe(THEME_TOKENS.length);
  });
});

describe("the blue theme", () => {
  const css = renderTokensCss(tokens);
  const block = (opener: string) => css.slice(css.indexOf(`\n${opener} {`)).split("\n}")[0] ?? "";

  it("holds the value tokens.css declares for every token, light under :root and dark under .dark", () => {
    for (const token of THEME_TOKENS) {
      expect(block(":root")).toContain(`  --${token}: ${blue.light[token]};`);
      expect(block(".dark")).toContain(`  --${token}: ${blue.dark[token]};`);
    }
  });
});
