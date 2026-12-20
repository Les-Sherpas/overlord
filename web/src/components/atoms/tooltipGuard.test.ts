/**
 * The guard behind the rule "one tooltip": every hover or focus label is drawn by `components/atoms/Tooltip.tsx`
 * (`Tip`, or its parts), in the theme's popover tokens. The web app's source may not set a native `title` on a DOM
 * element, draw its own `role="tooltip"` box, or import Base UI's tooltip. A change that trips this test is fixed by
 * using `Tip` (a `title` on `Button`, `Badge`, `StatusDot` and `Age` already does), never by adding its file here.
 * An iframe's `title` is its accessible name, not a tooltip, and is the one native `title` allowed.
 */
import { describe, expect, it } from "vitest";

const SOURCES: Record<string, string> = import.meta.glob(
  ["/src/**/*.{ts,tsx}", "!/src/**/*.test.{ts,tsx}", "!/src/**/*.stories.{ts,tsx}"],
  { eager: true, import: "default", query: "?raw" },
);

/** The marks of a tooltip drawn outside the shared component. */
const PATTERNS: Record<string, RegExp> = {
  "a native title on a DOM element (use Tip)":
    /<(?!iframe\b)[a-z][\w-]*\b(?:[^<>{}]|\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\})*?\stitle=/u,
  'a hand-made role="tooltip" box (use Tip or TooltipAt)': /role=["']tooltip["']/u,
  "a native title spread from an object beside an accessible name (use Tip)":
    /\{[^{}]*["']aria-label["'][^{}]*\btitle:/u,
  "a hand-made hover box in the popover's colours (use TooltipAt)":
    /(?=[^"'`]*\bpointer-events-none\b)(?=[^"'`]*\babsolute\b)[^"'`]*\bbg-popover\b/u,
  "Base UI's tooltip imported directly (use components/atoms/Tooltip)": /@base-ui\/react\/tooltip/u,
};

/** The files that may draw one: the component itself. */
const ALLOWED: Record<string, string> = {
  "components/atoms/Tooltip.tsx": "the shared tooltip",
  "features/sessions/graph/GraphCard.tsx":
    "the task graph's hover card: a task's facts (status, PR, session), not a label, in the popover tokens already",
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

describe("the one-tooltip rule", () => {
  it("lets no component draw a tooltip outside components/atoms/Tooltip", () => {
    expect(
      offenders(SOURCES),
      "Wrap the element in <Tip text=…> (components/atoms/Tooltip) instead of a native title or your own box",
    ).toEqual([]);
  });

  it("names every allowed file, so a moved or deleted one leaves the list", () => {
    const present = new Set(Object.keys(SOURCES).map((p) => p.replace("/src/", "")));
    expect(Object.keys(ALLOWED).filter((name) => !present.has(name))).toEqual([]);
  });

  it("recognises each way of drawing a tooltip", () => {
    const flagged = (text: string) => offenders({ "/src/x.tsx": text });
    expect(flagged('<span className="a" title="Copy">x</span>')).toHaveLength(1);
    expect(flagged("<button\n  onClick={() => go({ a: 1 })}\n  title={name}\n>")).toHaveLength(1);
    expect(flagged('<div role="tooltip">x</div>')).toHaveLength(1);
    expect(
      flagged('const named = { "aria-label": label, role: "img", title: label };'),
    ).toHaveLength(1);
    expect(
      flagged(
        '<div className="pointer-events-none absolute left-full rounded-md bg-popover px-2">',
      ),
    ).toHaveLength(1);
    expect(flagged('<div className="absolute rounded-md bg-popover px-2">')).toEqual([]);
    expect(flagged('import { Tooltip } from "@base-ui/react/tooltip";')).toHaveLength(1);
    expect(flagged('<iframe title="Artifact" src={u} />')).toEqual([]);
    expect(flagged('<Callout title="Not done">x</Callout>')).toEqual([]);
    expect(flagged('<span className="a">{title}</span>')).toEqual([]);
  });
});
