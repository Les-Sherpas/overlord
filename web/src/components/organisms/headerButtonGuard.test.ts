/**
 * The guard behind the rule "every header button is the shared component": a button drawn at the header's control size
 * (`size="header"`, `size="icon-header"`) or folded by the toolbar's `COMPACT_ICON` is made only in the files below.
 * They are the header's own components (`HeaderIconButton`, `HeaderToolButton`, the table toolbar's menus and search),
 * the controls of a bar's own line (the dock's tab strip, the sidebar head, a settings back arrow, inbox filters) and
 * the UI primitives. A page's header action or edge button is a `HeaderIconButton` or a `HeaderToolButton`; a change
 * that trips this test is fixed by using one (adding a variant there with its story if it lacks one), never by adding
 * its file here. A `HeaderToolButton` is the only place a primary tool recolours its icon: a primary fill with its own
 * `text-primary` is a blank square.
 */
import { describe, expect, it } from "vitest";

const SOURCES: Record<string, string> = import.meta.glob(
  ["/src/**/*.{ts,tsx}", "!/src/**/*.test.{ts,tsx}", "!/src/**/*.stories.{ts,tsx}"],
  { eager: true, import: "default", query: "?raw" },
);

const HEADER_SIZED = /size=\{?[^}>]*["'](?:icon-)?header["']|\bCOMPACT_ICON\b/u;

const ALLOWED: Record<string, string> = {
  "components/atoms/Input.tsx": "the field's header size",
  "components/molecules/Dialog.tsx": "the dialog's close",
  "components/molecules/HeaderIconButton.tsx": "the header icon button itself",
  "components/molecules/ImageViewer.tsx": "the viewer's own bar",
  "components/molecules/Sheet.tsx": "the sheet's close",
  "features/dock/DockTabs.tsx": "the tab strip's close",
  "features/inbox/InboxFilters.tsx": "the inbox's filter chips",
  "features/settings/SettingsPage.tsx": "a section's back arrow on a phone",
  "features/shell/BrandZone.tsx": "the sidebar head's fold control",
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
    expect(offenders({ "/src/x.tsx": '<Button size="header">' })).toEqual(["x.tsx"]);
    expect(offenders({ "/src/x.tsx": "<Button className={COMPACT_ICON}>" })).toEqual(["x.tsx"]);
    expect(offenders({ "/src/x.tsx": '<Button size="sm">' })).toEqual([]);
    expect(offenders({ "/src/x.tsx": '<Button size={c ? "icon-header" : "sm"}>' })).toEqual([
      "x.tsx",
    ]);
  });
});
