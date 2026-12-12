// `bun test scripts/lavish-eval/overflow.test.ts`: the overflow rule's pure parts; its browser measure runs only inside
// `just lavish-lint`.
import { describe, expect, test as it } from "bun:test";
import { parseCdnUrls, withTheme } from "./overflow.ts";

const DESIGN = `design:
  cdn_urls:
    tailwind: "https://cdn.jsdelivr.net/npm/@tailwindcss/browser@4.2.4/dist/index.global.js"
    daisyui: "https://cdn.jsdelivr.net/npm/daisyui@5.5.19/daisyui.css"
    daisyuiThemes: "https://cdn.jsdelivr.net/npm/daisyui@5.5.19/themes.css"
  versions:
`;

describe("parseCdnUrls", () => {
  it("reads the three URLs of design's cdn_urls", () => {
    expect(Object.keys(parseCdnUrls(DESIGN)).sort()).toEqual([
      "daisyui",
      "daisyuiThemes",
      "tailwind",
    ]);
  });
  it("names the key a candidate's design output lost", () => {
    expect(() => parseCdnUrls(DESIGN.replace(/ {4}daisyuiThemes.*\n/u, ""))).toThrow(
      "daisyuiThemes",
    );
  });
});

describe("withTheme", () => {
  it("puts the kit's stylesheet last in the body, or at the end of a page without one", () => {
    expect(withTheme("<body>x</body>")).toBe(
      '<body>x<link rel="stylesheet" href="/_overlord/theme.css"></body>',
    );
    expect(withTheme("<p>x</p>")).toEndWith('href="/_overlord/theme.css">');
  });
});
