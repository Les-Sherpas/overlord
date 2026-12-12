import { describe, expect, it } from "vitest";
import { blue } from "./blue";
import { builtinTheme } from "./builtins";
import {
  appliedThemeCache,
  customsWith,
  customsWithout,
  MAX_CUSTOM_THEMES,
  parseCustomThemes,
  replacesCustom,
  resolveTheme,
  serialiseCustomThemes,
  themeProperties,
} from "./themeStore";
import type { Theme } from "./themeTokens";

const mono = builtinTheme("monochrome") as Theme;
const dusk: Theme = { ...mono, id: "dusk", name: "Dusk" };

describe("custom themes in storage", () => {
  it("come back as they were stored", () => {
    expect(parseCustomThemes(serialiseCustomThemes([dusk]))).toEqual([dusk]);
    expect(serialiseCustomThemes([])).toBeNull();
  });

  it("drop what is not a whole, valid theme: bad JSON, a bad colour, a missing token, a built-in's id", () => {
    const tampered = (change: (t: Theme) => unknown) =>
      JSON.stringify([change(structuredClone(dusk))]);
    expect(parseCustomThemes("{")).toEqual([]);
    expect(parseCustomThemes('{"a":1}')).toEqual([]);
    expect(
      parseCustomThemes(tampered((t) => ({ ...t, light: { ...t.light, ring: "url(x)" } }))),
    ).toEqual([]);
    expect(
      parseCustomThemes(tampered((t) => ({ ...t, dark: { ...t.dark, ring: "red; x{}" } }))),
    ).toEqual([]);
    expect(
      parseCustomThemes(tampered((t) => ({ ...t, dark: { ...t.dark, ring: undefined } }))),
    ).toEqual([]);
    expect(parseCustomThemes(tampered((t) => ({ ...t, id: "blue", name: "Blue" })))).toEqual([]);
    expect(parseCustomThemes(tampered((t) => ({ ...t, id: "other" })))).toEqual([]);
    expect(parseCustomThemes(JSON.stringify([dusk, dusk]))).toEqual([dusk]);
  });
});

describe("choosing and changing", () => {
  it("resolves an id to a built-in or custom theme, else blue", () => {
    expect(resolveTheme("monochrome", [])).toBe(mono);
    expect(resolveTheme("dusk", [dusk])).toBe(dusk);
    expect(resolveTheme("dusk", [])).toBe(blue);
    expect(resolveTheme(null, [dusk])).toBe(blue);
  });

  it("replaces the custom theme of the same name and adds others, up to a limit", () => {
    const changed = { ...dusk, description: "new" };
    expect(replacesCustom([dusk], changed)).toBe(true);
    expect(customsWith([dusk], changed)).toEqual([changed]);
    const full = Array.from({ length: MAX_CUSTOM_THEMES }, (_, i) => ({
      ...dusk,
      id: `t${i}`,
      name: `t${i}`,
    }));
    expect(customsWith(full, dusk)).toBeNull();
    expect(customsWith(full, full[0] as Theme)).toHaveLength(MAX_CUSTOM_THEMES);
    expect(customsWithout([dusk], "dusk")).toEqual([]);
  });
});

describe("drawing a theme", () => {
  it("is one custom property per token and scheme, and nothing for blue", () => {
    const props = themeProperties(mono, "dark");
    expect(props).toHaveLength(52);
    expect(props).toContainEqual(["--background", mono.dark.background]);
    expect(appliedThemeCache(blue)).toBeNull();
    expect(JSON.parse(appliedThemeCache(mono) ?? "null")).toEqual({
      dark: Object.fromEntries(themeProperties(mono, "dark")),
      light: Object.fromEntries(themeProperties(mono, "light")),
    });
  });

  it("refuses to draw a value that is not a colour literal", () => {
    const bad = { ...dusk, light: { ...dusk.light, ring: "url(x)" } };
    expect(() => themeProperties(bad, "light")).toThrow(/ring is not a colour literal/u);
  });
});
