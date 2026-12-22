import { describe, expect, it } from "vitest";
import { BUILTIN_THEMES, builtinTheme } from "./builtins";
import { exportThemeYaml } from "./themeExport";
import { describeIssue, MAX_THEME_YAML_CHARS, parseThemeYaml, themeIdOf } from "./themeYaml";

function failures(text: string): string[] {
  const result = parseThemeYaml(text);
  if (result.ok) {
    throw new Error(`expected a refusal, got theme ${result.theme.id}`);
  }
  return result.issues.map(describeIssue);
}

const valid = `
name: Dusk
description: A purple evening
tokens:
  light:
    primary: "#6a3fb5"
    ring: rgb(106 63 181)
  dark:
    primary: "oklch(0.8 0.12 300)"
    selection: hsl(300 40% 60% / 0.3)
`;

describe("parseThemeYaml", () => {
  it("accepts a theme that names a few tokens and takes the rest from blue", () => {
    const result = parseThemeYaml(valid);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    const blue = builtinTheme("blue");
    expect(result.theme.id).toBe("dusk");
    expect(result.theme.description).toBe("A purple evening");
    expect(result.theme.light.primary).toBe("#6a3fb5");
    expect(result.theme.dark.primary).toBe("oklch(0.8 0.12 300)");
    expect(result.theme.light.background).toBe(blue?.light.background);
    expect(result.theme.dark.card).toBe(blue?.dark.card);
  });

  it("takes the unlisted tokens from the named base", () => {
    const result = parseThemeYaml(
      `name: Grey\nbase: monochrome\ntokens:\n  dark:\n    ring: "#fff"\n`,
    );
    expect(result.ok && result.theme.dark.background).toBe(
      builtinTheme("monochrome")?.dark.background,
    );
    expect(result.ok && result.theme.dark.ring).toBe("#fff");
    expect(result.ok && result.theme.light.card).toBe(builtinTheme("monochrome")?.light.card);
  });

  it("accepts every hex length and the colour functions", () => {
    for (const colour of [
      "#abc",
      "#abcd",
      "#aabbcc",
      "#aabbccdd",
      "rgb(1, 2, 3)",
      "rgba(1 2 3 / 50%)",
      "rgb(5% 2 3)",
      "rgba(10%, 20%, 30%, .5)",
      "hsl(120deg 50% 40%)",
      "hsla(120, 50%, 40%, 25%)",
      "oklch(.7 .1 150)",
    ]) {
      expect(
        parseThemeYaml(`name: T\ntokens:\n  light:\n    ring: ${JSON.stringify(colour)}\n`).ok,
      ).toBe(true);
    }
  });

  it.each([
    ["a url()", 'url("https://evil.example/x.png")'],
    ["a var()", "var(--foreground)"],
    ["a declaration break-out", "rgb(0 0 0); } body { display: none"],
    ["a brace break-out", "#fff} body{background:red"],
    ["an @import", '#fff; @import "x.css"'],
    ["a calc()", "calc(1px + 2px)"],
    ["color-mix()", "color-mix(in srgb, red 50%, blue)"],
    ["a keyword", "red"],
    ["an expression()", "expression(alert(1))"],
    ["a nested call", "rgb(var(--x) 2 3)"],
    ["a comment", "#fff /* x */"],
    ["a wrong hex length", "#12345"],
    ["too few numbers", "rgb(1 2)"],
    ["too many numbers", "rgb(1 2 3 4 5)"],
    ["a repeated comma", "rgb(1,, 2, 3)"],
    ["mixed separators", "rgb(1, 2 3)"],
    ["alpha without a slash in modern syntax", "rgb(1 2 3 0.5)"],
    ["a slash between channels", "rgb(1 / 2 3)"],
    ["a mixed unit legacy RGB", "rgb(1, 20%, 3)"],
    ["a hue unit on an RGB channel", "rgb(1deg 2 3)"],
    ["missing HSL percentages", "hsl(120 50 40%)"],
    ["an OKLCH legacy separator", "oklch(.7, .1, 150)"],
    ["an incomplete decimal", "rgb(1. 2 3)"],
    ["a non-CSS whitespace separator", "rgb(1\u00a02 3)"],
    ["an oversized value", `rgb(${"1".repeat(80)} 2 3)`],
  ])("refuses %s as a colour, naming the key and its line", (_what, value) => {
    const [first] = failures(
      `name: Bad\ntokens:\n  dark:\n    primary: ${JSON.stringify(value)}\n`,
    );
    expect(first).toMatch(/^line 4, tokens\.dark\.primary: /u);
  });

  it("refuses an unknown token and an unknown section, by line", () => {
    expect(
      failures("name: T\ntokens:\n  light:\n    background: '#fff'\n    chrome: '#000'\n"),
    ).toEqual(['line 5, tokens.light.chrome: unknown token "chrome"']);
    expect(failures("name: T\ntokens:\n  sepia:\n    ring: '#000'\n")).toEqual([
      "line 3, tokens.sepia: unknown section: use light or dark",
    ]);
  });

  it("refuses a derived token, a layout token and CSS custom property syntax as token names", () => {
    for (const key of ["hl-token-keyword", "nav-user", "radius", "--primary", "primary; x"]) {
      expect(
        failures(`name: T\ntokens:\n  light:\n    ${JSON.stringify(key)}: "#fff"\n`)[0],
      ).toContain("unknown token");
    }
  });

  it("says an unquoted hex colour needs quotes", () => {
    expect(failures("name: T\ntokens:\n  light:\n    primary: #6a3fb5\n")).toEqual([
      "line 4, tokens.light.primary: has no value (quote a hex colour: an unquoted # starts a YAML comment)",
    ]);
  });

  it("reports every problem, not only the first", () => {
    const issues = failures(
      "name: T\nextra: 1\ntokens:\n  light:\n    primary: red\n    ring: blue\n",
    );
    expect(issues).toHaveLength(3);
    expect(issues[0]).toContain("line 2, extra: unknown key");
  });

  it("refuses YAML that is more than data: tags, anchors, aliases, duplicates, several documents", () => {
    expect(failures("name: !!js/function 'x'\ntokens: {}\n").length).toBeGreaterThan(0);
    expect(failures("name: &a T\ntokens:\n  light:\n    ring: '#fff'\n").join()).toContain(
      "anchors are not allowed",
    );
    expect(
      failures("x: &a '#fff'\nname: T\ntokens:\n  light:\n    ring: *a\n").length,
    ).toBeGreaterThan(0);
    expect(failures("name: A\nname: B\ntokens: {}\n").join()).toMatch(/unique/iu);
    expect(failures("name: A\ntokens: {}\n---\nname: B\n").length).toBeGreaterThan(0);
  });

  it("refuses text that is not a theme", () => {
    expect(failures("just words")[0]).toMatch(/map/u);
    expect(failures("- a\n- b\n")[0]).toMatch(/map/u);
    expect(failures("name: [unclosed\n").length).toBeGreaterThan(0);
    expect(failures("tokens: {}\n")).toEqual(["name: is required"]);
    expect(failures("name: T\n")).toEqual(["tokens: is required"]);
    expect(failures("name: T\ntokens: {light: '#fff'}\n")[0]).toContain("tokens.light");
  });

  it("refuses a file over the size limit before parsing it", () => {
    const text = `name: T\n# ${"x".repeat(MAX_THEME_YAML_CHARS)}\ntokens: {}\n`;
    expect(failures(text)).toEqual([
      `the file is ${text.length} characters, over the ${MAX_THEME_YAML_CHARS} limit`,
    ]);
  });

  it("refuses a built-in's name, however spelled, an unknown base, and an unusable name", () => {
    expect(failures("name: Blue\ntokens: {}\n")[0]).toContain("built-in theme");
    expect(failures("name: ' soft  GREEN '\ntokens: {}\n")[0]).toContain("built-in theme");
    expect(failures("name: T\nbase: dusk\ntokens: {}\n")[0]).toContain(
      "not a built-in theme (blue, monochrome, soft-green, colors, warm)",
    );
    expect(failures("name: '!!!'\ntokens: {}\n")[0]).toContain("at least one letter");
    expect(failures(`name: ${"n".repeat(49)}\ntokens: {}\n`)[0]).toContain("at most 48");
  });
});

describe("exportThemeYaml", () => {
  it("gives back the same theme from any built-in, once renamed", () => {
    for (const theme of BUILTIN_THEMES) {
      const text = exportThemeYaml(theme).replace(/^name: .*$/mu, "name: Copy");
      const back = parseThemeYaml(text);
      expect(back.ok && back.theme).toEqual({ ...theme, id: "copy", name: "Copy" });
    }
  });

  it("gives back an imported custom theme unchanged, description and all", () => {
    const first = parseThemeYaml(valid);
    if (!first.ok) throw new Error("fixture refused");
    const second = parseThemeYaml(exportThemeYaml(first.theme));
    expect(second).toEqual({ ok: true, theme: first.theme });
  });

  it("starts with how to edit and import it, and groups the tokens", () => {
    const text = exportThemeYaml(BUILTIN_THEMES[0] ?? (undefined as never));
    expect(text.startsWith("# An Overlord colour theme.")).toBe(true);
    expect(text).toContain("    # Surfaces:");
    expect(text).toContain('    primary: "rgb(10 110 125)"');
  });
});

describe("themeIdOf", () => {
  it("slugs a name", () => {
    expect(themeIdOf("Dusk Blue")).toBe("dusk-blue");
    expect(themeIdOf("Crème brûlée!")).toBe("creme-brulee");
    expect(themeIdOf("   ")).toBe("");
  });
});
