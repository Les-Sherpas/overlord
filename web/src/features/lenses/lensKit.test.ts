import { describe, expect, it } from "vitest";
import { LENS_KIT_SHEET } from "./lensKit";

describe("the design system a lens frame inlines", () => {
  it("orders the frame's element rules under the kit before any rule", () => {
    expect(LENS_KIT_SHEET.startsWith("@layer lens-base, components;")).toBe(true);
  });

  it("carries the kit's classes and the tokens they read", () => {
    for (const rule of [".ov-card", ".ov-list", ".ov-row", ".ov-stat", ".ov-badge"]) {
      expect(LENS_KIT_SHEET, rule).toContain(rule);
    }
    for (const token of ["--spacing:", "--text-sm:", "--radius-md:"]) {
      expect(LENS_KIT_SHEET, token).toContain(token);
    }
  });

  it("loads nothing: no link, import, url() or font face, which the frame's CSP would refuse anyway", () => {
    expect(LENS_KIT_SHEET).not.toMatch(/<link|@import|url\(|@font-face|https?:/u);
  });
});
