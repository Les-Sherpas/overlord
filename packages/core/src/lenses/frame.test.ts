import { describe, expect, it } from "vitest";
import {
  isLensEscape,
  isLensOpen,
  LENS_ANNOTATE,
  LENS_CSP,
  LENS_ELEMENT,
  LENS_ESCAPE,
  LENS_FRAME_CSP,
  LENS_HEIGHT,
  LENS_IMAGE,
  LENS_OPEN,
  LENS_WHEEL,
  type LensTheme,
  lensBaseSheet,
  lensDocument,
  lensElementOf,
  lensHeightOf,
  lensImageOf,
  lensLoopGuard,
  lensWheelOf,
  OPEN_SCRIPT,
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

describe("the lens document", () => {
  const doc = lensDocument(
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

  it("is served under a frame CSP that is the lens CSP, sandboxed, framed by the app alone (as overlordd sends it)", () => {
    expect(LENS_FRAME_CSP).toBe(
      "sandbox allow-scripts; default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'",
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

describe("the frame never scrolls itself", () => {
  it("hides the document's own overflow, so no scrollbar takes width the height was measured at", () => {
    expect(lensBaseSheet(DARK)).toMatch(/:where\(html\)\{[^}]*overflow:hidden/u);
  });
});

describe("the picture a frame asks to open", () => {
  const png = "data:image/png;base64,AAAA";

  it("takes a raster data URI with its name, and falls back to a generic name", () => {
    expect(lensImageOf({ kind: LENS_IMAGE, name: " Graph ", src: png })).toEqual({
      name: "Graph",
      src: png,
    });
    expect(lensImageOf({ kind: LENS_IMAGE, name: "", src: png })?.name).toBe("Picture");
  });

  it("refuses an SVG (script could run once opened in a tab of the app's origin), a remote URL and another message", () => {
    expect(
      lensImageOf({ kind: LENS_IMAGE, name: "x", src: "data:image/svg+xml,<svg/>" }),
    ).toBeNull();
    expect(
      lensImageOf({ kind: LENS_IMAGE, name: "x", src: "https://example.org/a.png" }),
    ).toBeNull();
    expect(lensImageOf({ kind: "other", src: png })).toBeNull();
    expect(lensImageOf(null)).toBeNull();
  });
});

describe("the host's resize-loop guard", () => {
  it("follows a handful of changes, then stops for good once a burst passes the limit", () => {
    const follow = lensLoopGuard(3, 1000);
    expect([0, 10, 20].map((at) => follow(at))).toEqual([true, true, true]);
    expect(follow(30)).toBe(false);
    expect(follow(5000)).toBe(false);
  });

  it("forgets changes older than its window", () => {
    const follow = lensLoopGuard(2, 100);
    expect([0, 150, 300, 450].map((at) => follow(at))).toEqual([true, true, true, true]);
  });
});

describe("a lens document's element picker", () => {
  it("is absent unless the document is drawn with annotate", () => {
    const plain = lensDocument("<p>hi</p>", "", "");
    expect(plain).not.toContain(LENS_ANNOTATE);
    expect(plain).not.toContain(LENS_ELEMENT);
    const picking = lensDocument("<p>hi</p>", "", "", { annotate: true });
    expect(picking).toContain(LENS_ANNOTATE);
    expect(picking).toContain(LENS_ELEMENT);
    expect(picking).toContain(`content="${LENS_CSP}"`);
  });

  it("reads the picker's message as a Picked and refuses a malformed one", () => {
    const rect = { height: 20, width: 100, x: 4, y: 8 };
    expect(
      lensElementOf({ kind: LENS_ELEMENT, rect, selector: "#a", tag: "p", text: "x".repeat(3000) }),
    ).toEqual({ rect, selector: "#a", tag: "p", text: "x".repeat(2000) });
    expect(
      lensElementOf({ kind: LENS_ELEMENT, rect: { x: 1 }, selector: "#a", tag: "p", text: "" }),
    ).toBeNull();
    expect(lensElementOf({ kind: "other", rect, selector: "#a", tag: "p", text: "" })).toBeNull();
    expect(lensElementOf(null)).toBeNull();
  });
});

describe("the wheel turn a frame hands to its host", () => {
  it("reads only its own message with finite deltas", () => {
    expect(lensWheelOf({ deltaMode: 0, deltaX: 4, deltaY: -120, kind: LENS_WHEEL })).toEqual({
      dx: 4,
      dy: -120,
      mode: "pixel",
    });
    expect(lensWheelOf({ deltaMode: 2, deltaX: 0, deltaY: 1, kind: LENS_WHEEL })?.mode).toBe(
      "page",
    );
    expect(lensWheelOf({ deltaMode: 0, deltaX: 0, deltaY: 1, kind: "other" })).toBeNull();
    expect(
      lensWheelOf({ deltaMode: 0, deltaX: 0, deltaY: Number.NaN, kind: LENS_WHEEL }),
    ).toBeNull();
    expect(lensWheelOf({ deltaMode: 0, deltaX: "0", deltaY: 1, kind: LENS_WHEEL })).toBeNull();
    expect(lensWheelOf({ deltaMode: 7, deltaX: 0, deltaY: 1, kind: LENS_WHEEL })).toBeNull();
  });
});

describe("a lens document's open-on-click script", () => {
  it("is part of every document, and its two messages are read by their kind alone", () => {
    expect(lensDocument("<p>x</p>", "", "")).toContain(`<script>${OPEN_SCRIPT}</script>`);
    expect(isLensOpen({ kind: LENS_OPEN })).toBe(true);
    expect(isLensOpen({ kind: LENS_ESCAPE })).toBe(false);
    expect(isLensEscape({ kind: LENS_ESCAPE })).toBe(true);
    expect(isLensEscape(null)).toBe(false);
  });
});
