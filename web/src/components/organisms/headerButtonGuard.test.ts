/**
 * The guard behind the rule "every header button is the shared component": a button folded by the toolbar's
 * `COMPACT_ICON` is made only in the files below. They are the header's own components (`HeaderIconButton`,
 * `HeaderToolButton`, the table toolbar's menus and search). A page's header action or edge button is a `HeaderIconButton` or a `HeaderToolButton`; a change
 * that trips this test is fixed by using one (adding a variant there with its story if it lacks one), never by adding
 * its file here. A `HeaderToolButton` is the only place a primary tool recolours its icon: a primary fill with its own
 * `text-primary` is a blank square.
 */
import { describe, expect, it } from "vitest";

const SOURCES: Record<string, string> = import.meta.glob(
  ["/src/**/*.{ts,tsx}", "!/src/**/*.test.{ts,tsx}", "!/src/**/*.stories.{ts,tsx}"],
  { eager: true, import: "default", query: "?raw" },
);

const HEADER_SIZED = /\bCOMPACT_ICON\b/u;

const ALLOWED: Record<string, string> = {
  "features/table/HeaderToolButton.tsx": "the page tool, the shared component",
  "features/table/Search.tsx": "the toolbar's search",
  "features/table/compact.ts": "the compact fold itself",
  "features/table/toolbarMenus.tsx": "the toolbar's Filter and View menus",
};

function offenders(sources: Record<string, string>): string[] {
  return Object.entries(sources)
    .map(([path, text]) => [path.replace("/src/", ""), text] as const)
    .filter(([name, text]) => HEADER_SIZED.test(text) && ALLOWED[name] === undefined)
    .map(([name]) => name);
}

describe("header buttons", () => {
  it("are drawn only by the shared header components", () => {
    expect(offenders(SOURCES)).toEqual([]);
  });

  it("name every allowed file, so a moved or deleted one leaves the list", () => {
    const present = new Set(Object.keys(SOURCES).map((p) => p.replace("/src/", "")));
    expect(Object.keys(ALLOWED).filter((name) => !present.has(name))).toEqual([]);
  });

  it("recognise a hand-rolled header button", () => {
    expect(offenders({ "/src/x.tsx": "<Button className={COMPACT_ICON}>" })).toEqual(["x.tsx"]);
    expect(offenders({ "/src/x.tsx": '<Button size="dense">' })).toEqual([]);
  });
});
