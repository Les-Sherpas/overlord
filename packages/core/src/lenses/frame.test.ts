import { describe, expect, it } from "vitest";
import {
  LENS_CSP,
  LENS_HEIGHT,
  LENS_IMAGE,
  type LensTheme,
  lensBaseSheet,
  lensHeightOf,
  lensImageOf,
  lensLoopGuard,
  lensSrcDoc,
} from "./frame";

const TEXT = { family: "Geist, sans-serif", leading: "1.6", mono: "monospace", size: "13px" };
const DARK: LensTheme = {
  colours: { "card-foreground": "rgb(236 238 242)", border: "rgb(40 44 52)" },
  scheme: "dark",
  text: TEXT,
};
const LIGHT: LensTheme = {
  colours: { "card-foreground": "rgb(26 29 36)", border: "rgb(220 223 230)" },
  scheme: "light",
  text: TEXT,
};

describe("the card base sheet", () => {
  it("switches its colours and color-scheme with the theme", () => {
    const dark = lensBaseSheet(DARK);
    const light = lensBaseSheet(LIGHT);
    expect(dark).toContain("color-scheme:dark");
    expect(dark).toContain("--card-foreground:rgb(236 238 242)");
    expect(light).toContain("color-scheme:light");
    expect(light).toContain("--card-foreground:rgb(26 29 36)");
    expect(light).not.toContain("rgb(236 238 242)");
  });

  it("styles elements only under :where(), so a card's own rule always wins", () => {
    const rules = lensBaseSheet(DARK)
      .split("\n")
      .filter((line) => /^[a-z:]/u.test(line));
    const weighted = rules.filter(
      (rule) => !rule.startsWith(":where(") && !rule.startsWith("::selection"),
    );
    expect(weighted.slice(1)).toEqual([]);
  });

  it("drops a value that could close the style element it is written into", () => {
    const sheet = lensBaseSheet({
      ...DARK,
      colours: { ...DARK.colours, primary: "red</style><script>alert(1)</script>" },
    });
    expect(sheet).not.toContain("</style>");
    expect(sheet).not.toContain("--primary");
  });
});

describe("the card srcdoc", () => {
  const doc = lensSrcDoc(
    "<p>Body</p><style>p{color:red}</style>",
    lensBaseSheet(DARK),
    "@layer lens-base, components;.ov-row{display:flex}",
  );

  it("opens with the CSP, which is as strict as before", () => {
    expect(
      doc.startsWith(`<meta http-equiv="Content-Security-Policy" content="${LENS_CSP}">`),
    ).toBe(true);
    expect(LENS_CSP).toBe(
      "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:",
    );
  });

  it("carries the base sheet before the card's body and its own style", () => {
    expect(doc.indexOf("--card-foreground")).toBeGreaterThan(
      doc.indexOf("Content-Security-Policy"),
    );
    expect(doc.indexOf("--card-foreground")).toBeLessThan(doc.indexOf("<p>Body</p>"));
    expect(doc.indexOf("--card-foreground")).toBeLessThan(doc.indexOf("p{color:red}"));
  });

  it("puts the element rules in the lens-base layer, so a kit class or the lens's own style wins over them", () => {
    const sheet = lensBaseSheet(DARK);
    expect(sheet).toContain("@layer lens-base{");
    expect(doc.indexOf("@layer lens-base, components;")).toBeLessThan(
      doc.indexOf("@layer lens-base{"),
    );
  });

  it("uses no network: no link, import, url() or font face of its own", () => {
    const own = doc.slice(0, doc.indexOf("<p>Body</p>"));
    expect(own).not.toMatch(/<link|@import|url\(|@font-face|https?:/u);
  });
});

describe("the height a frame reports", () => {
  it("reads only its own message with a finite, non-negative number", () => {
    expect(lensHeightOf({ height: 120, kind: LENS_HEIGHT })).toBe(120);
    expect(lensHeightOf({ height: 120, kind: "other" })).toBeNull();
    expect(lensHeightOf({ height: -1, kind: LENS_HEIGHT })).toBeNull();
    expect(lensHeightOf({ height: Number.NaN, kind: LENS_HEIGHT })).toBeNull();
    expect(lensHeightOf({ height: "9", kind: LENS_HEIGHT })).toBeNull();
    expect(lensHeightOf(null)).toBeNull();
  });
});
