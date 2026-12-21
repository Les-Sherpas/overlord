/**
 * The guard behind the rule "one button": every button of the app is `components/atoms/Button.tsx`, a few variants by
 * what it does and a few sizes by where it sits (DESIGN.md, Buttons). The web app's source may not write a native
 * `<button>` (as an element or as a `render={<button />}`), nor import Base UI's button. A change that trips this test
 * is fixed with a `Button` (a `variant="bare"` for a trigger whose look is another component's, a `variant="row"` for
 * a whole list row), and a look that no variant has is a new variant on `Button` with its story, never a native
 * `<button>` here. A link drawn as a button is `buttonVariants(...)` on its `<a>`.
 */
import { describe, expect, it } from "vitest";

const SOURCES: Record<string, string> = import.meta.glob(
  ["/src/**/*.{ts,tsx}", "!/src/**/*.test.{ts,tsx}", "!/src/**/*.stories.{ts,tsx}"],
  { eager: true, import: "default", query: "?raw" },
);

/** The marks of a button drawn outside the shared component. */
const PATTERNS: Record<string, RegExp> = {
  "a native <button> element (use Button)": /<button[\s/>]/u,
  'a native createElement("button") (use Button)': /createElement\(\s*["']button["']/u,
  "Base UI's button imported directly (use components/atoms/Button)": /@base-ui\/react\/button/u,
};

/** The files that may draw one: the component itself. */
const ALLOWED: Record<string, string> = {
  "components/atoms/Button.tsx": "the shared button",
};

function offenders(sources: Readonly<Record<string, string>>): string[] {
  const found: string[] = [];
  for (const [path, text] of Object.entries(sources)) {
    const name = path.replace("/src/", "");
    if (name in ALLOWED) {
      continue;
    }
    for (const [what, pattern] of Object.entries(PATTERNS)) {
      if (pattern.test(text)) {
        found.push(`${name}: ${what}`);
      }
    }
  }
  return found;
}

describe("the one-button rule", () => {
  it("lets no component draw a button outside components/atoms/Button", () => {
    expect(
      offenders(SOURCES),
      "Use <Button variant=… size=…> (components/atoms/Button); a missing look is a new variant there, with its story",
    ).toEqual([]);
  });

  it("names every allowed file, so a moved or deleted one leaves the list", () => {
    const present = new Set(Object.keys(SOURCES).map((p) => p.replace("/src/", "")));
    expect(Object.keys(ALLOWED).filter((name) => !present.has(name))).toEqual([]);
  });

  it("recognises each way of drawing a native button", () => {
    const flagged = (text: string) => offenders({ "/src/x.tsx": text });
    expect(flagged('<button type="button">x</button>')).toHaveLength(1);
    expect(flagged("<button\n  onClick={go}\n>")).toHaveLength(1);
    expect(flagged('<Trigger render={<button type="button" />} />')).toHaveLength(1);
    expect(flagged('import { Button } from "@base-ui/react/button";')).toHaveLength(1);
    expect(flagged('<Button variant="bare">x</Button>')).toEqual([]);
    expect(flagged('<ButtonGroup className="a">x</ButtonGroup>')).toEqual([]);
  });
});
