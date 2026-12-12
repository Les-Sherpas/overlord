import { describe, expect, it } from "vitest";
import { BUILTIN_THEMES } from "./builtins";
import { measureContrast } from "./themeContrast";

/** Pairs the shipped theme misses today; its look is not to change, so they are pinned rather than fixed. */
const BLUE_MISSES = [
  "light ok-core on background",
  "light warn-core on background",
  "light warn-core on card",
  "dark subtle-foreground on popover",
];

describe("built-in theme contrast", () => {
  for (const theme of BUILTIN_THEMES) {
    it(`${theme.id} meets 4.5:1 for text and 3:1 for UI on every pair${theme.id === "blue" ? " but the pinned ones" : ""}`, () => {
      const missed = measureContrast(theme)
        .filter((r) => !r.passes)
        .map((r) => `${r.scheme} ${r.foreground} on ${r.background}`);
      expect(missed).toEqual(theme.id === "blue" ? BLUE_MISSES : []);
    });
  }
});
