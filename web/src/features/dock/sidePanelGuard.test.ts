/**
 * The guard behind the rule "every right-side panel opens as a tab of the right dock": the web app's source may draw a
 * side column, an overlay drawer or a right-anchored full-height container only in the files below, which are the dock
 * itself (its column, its sheet, the slot it slides in) and the UI primitives and left navigation that are not panels.
 * A list page's row panel (a todo, a ticket) is an `ItemSlot` that portals its body into the dock's tab; a modal
 * dialog for a confirmation or a short form is not a side panel and is not matched. A change that trips this test is
 * fixed by opening its panel as a dock tab, never by adding its file here.
 */
import { describe, expect, it } from "vitest";

const SOURCES: Record<string, string> = import.meta.glob(
  ["/src/**/*.{ts,tsx}", "!/src/**/*.test.{ts,tsx}", "!/src/**/*.stories.{ts,tsx}"],
  { eager: true, import: "default", query: "?raw" },
);

/** A side panel's marks in source: a landmark column, an overlay drawer, a column anchored to the right edge. */
const PATTERNS: Record<string, RegExp> = {
  "a complementary landmark (<aside> or role=complementary)":
    /<aside\b|role=["']complementary["']/u,
  "an overlay drawer (SheetContent or Drawer)": /<(?:SheetContent|Drawer\w*)\b/u,
  "a container anchored to the right edge over the full height":
    /(?=[^"'`]*\binset-y-0\b)[^"'`]*(?:^|[\s"'`])(?:md:|lg:)?(?:right-0|end-0)\b/u,
};

/** The files that may draw them, each with what it is. */
const ALLOWED: Record<string, string> = {
  "components/ui/sheet.tsx": "the Sheet primitive",
  "components/ui/sidebar.tsx": "the left navigation and its mobile sheet",
  "features/chat/navigator/Navigator.tsx": "the chat's contents list, a bottom sheet on a phone",
  "features/chat/PendingDock.tsx":
    "what waits on the owner over a chat's composer, a bottom sheet on a phone only (drawn in place at the desk)",
  "features/dock/Dock.tsx": "the right dock: its column and its sheet, the host of every tab",
  "features/dock/DockSlot.tsx": "the slot the dock column slides in",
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

describe("the right-zone rule", () => {
  it("lets no component draw a side panel outside the right dock's tab host", () => {
    expect(
      offenders(SOURCES),
      "Open the panel as a dock tab (ItemSlot in features/dock/tabs) instead of drawing its own side column, drawer or close button",
    ).toEqual([]);
  });

  it("names every allowed file, so a moved or deleted one leaves the list", () => {
    const present = new Set(Object.keys(SOURCES).map((p) => p.replace("/src/", "")));
    expect(Object.keys(ALLOWED).filter((name) => !present.has(name))).toEqual([]);
  });

  it("recognises each way of drawing a side panel", () => {
    const flagged = (text: string) => offenders({ "/src/x.tsx": text });
    expect(flagged("<aside className='w-80'>")).toHaveLength(1);
    expect(flagged('<section role="complementary">')).toHaveLength(1);
    expect(flagged("<SheetContent side='right'>")).toHaveLength(1);
    expect(flagged('<div className="fixed inset-y-0 right-0 w-96 bg-card">')).toHaveLength(1);
    expect(flagged('<div className="absolute right-0 inset-y-0">')).toHaveLength(1);
    expect(flagged('<div className="absolute top-1 right-1">')).toEqual([]);
    expect(flagged("<Dialog><DialogContent>")).toEqual([]);
  });
});
