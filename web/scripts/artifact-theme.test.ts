// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  COLOUR_TOKENS,
  COLOURS,
  contrast,
  FILLED,
  type Rgb,
  renderTheme,
} from "./artifact-theme.ts";

const TOKENS = readFileSync(new URL("../src/tokens.css", import.meta.url), "utf8");
const LIGHT = ":root:root [data-theme]";
const DARK = ':root:root[data-overlord-scheme="dark"] [data-theme]';

/** The declarations of the rule whose selector list ends with `selector`. */
function declarations(css: string, selector: string): Map<string, string> {
  const start = css.indexOf(`${selector} {`);
  const body = css.slice(start, css.indexOf("\n}", start));
  return new Map(
    [...body.matchAll(/^ {2}([\w-]+): (.+);$/gmu)].map(([, name = "", value = ""]) => [
      name,
      value,
    ]),
  );
}

function rgbOf(value: string | undefined): Rgb {
  const [, r = "", g = "", b = ""] = /^rgb\((\d+) (\d+) (\d+)\)$/u.exec(value ?? "") ?? [];
  return [Number(r), Number(g), Number(b)];
}

describe("renderTheme", () => {
  const css = renderTheme(TOKENS);

  it("sets every daisyUI colour from tokens.css, light by default and dark under the scheme attribute", () => {
    const light = declarations(css, LIGHT);
    const dark = declarations(css, DARK);
    for (const name of Object.keys(COLOURS)) {
      expect(light.get(`--color-${name}`)).toMatch(/^rgb\(\d+ \d+ \d+\)$/u);
      expect(dark.get(`--color-${name}`)).toMatch(/^rgb\(\d+ \d+ \d+\)$/u);
    }
    expect(light.get("--color-base-100")).toBe("rgb(251 251 252)");
    expect(dark.get("--color-base-100")).toBe("rgb(26 29 36)");
    expect(light.get("--color-base-200")).toBe("rgb(233 235 239)");
    expect(light.get("--color-primary-content")).toBe("rgb(255 255 255)");
    expect(light.get("--radius-box")).toBe("0.375rem");
    expect(light.get("--radius-field")).toBe("0.25rem");
    expect(light.get("color-scheme")).toBe("light");
    expect(dark.get("color-scheme")).toBe("dark");
    expect(light.get("font-family")).toBe("var(--font-sans)");
  });

  it("outranks any daisyUI theme the page picks: doubled :root, and the same under every [data-theme]", () => {
    expect(css).toContain(":root:root,\n:root:root [data-theme] {");
    expect(css).toContain(
      ':root:root[data-overlord-scheme="dark"],\n:root:root[data-overlord-scheme="dark"] [data-theme] {',
    );
  });

  it("draws every -content colour legibly on its fill, in both schemes", () => {
    for (const selector of [LIGHT, DARK]) {
      const rule = declarations(css, selector);
      for (const name of FILLED) {
        const fill = rgbOf(rule.get(`--color-${name}`));
        const content = rgbOf(rule.get(`--color-${name}-content`));
        expect(contrast(fill, content), `${selector} ${name}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("draws the status colours as text on both surfaces, in both schemes", () => {
    for (const selector of [LIGHT, DARK]) {
      const rule = declarations(css, selector);
      for (const surface of ["base-100", "base-200"]) {
        for (const name of ["success", "warning", "error", "primary", "info"]) {
          expect(
            contrast(rgbOf(rule.get(`--color-${name}`)), rgbOf(rule.get(`--color-${surface}`))),
            `${selector} ${name} on ${surface}`,
          ).toBeGreaterThanOrEqual(4.5);
        }
      }
    }
  });

  it("keeps a bordered card visible on the page, and the page apart from its surfaces, in both schemes", () => {
    for (const selector of [LIGHT, DARK]) {
      const rule = declarations(css, selector);
      const colour = (name: string) => rgbOf(rule.get(`--color-${name}`));
      expect(contrast(colour("base-300"), colour("base-200")), selector).toBeGreaterThanOrEqual(
        1.4,
      );
      expect(contrast(colour("base-100"), colour("base-200")), selector).toBeGreaterThanOrEqual(
        1.1,
      );
    }
  });

  it("gives accent a fill of its own, not primary's", () => {
    for (const selector of [LIGHT, DARK]) {
      const rule = declarations(css, selector);
      expect(rule.get("--color-accent")).not.toBe(rule.get("--color-primary"));
    }
  });

  it("gives the page root the card colours, for a page that styles nothing", () => {
    expect(declarations(css, "html").get("background")).toBe("var(--color-base-100)");
  });

  it.each([...new Set([...COLOUR_TOKENS, "primary-foreground", "card", "foreground"])])(
    "fails the build when tokens.css loses --%s",
    (token) => {
      expect(() => renderTheme(TOKENS.replaceAll(`--${token}:`, `--gone-${token}:`))).toThrow(
        `--${token} `,
      );
    },
  );
});
