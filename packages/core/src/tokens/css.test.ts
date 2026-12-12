import { describe, expect, it } from "vitest";
import { renderTokensCss } from "./css";
import { tokens } from "./tokens";

describe("renderTokensCss", () => {
  const css = renderTokensCss(tokens);

  it("derives the motion custom properties from the Motion units", () => {
    expect(css).toContain("--motion-fast: 100ms;");
    expect(css).toContain("--motion-duration: 150ms;");
    expect(css).toContain("--motion-slow: 240ms;");
    expect(css).toContain("--ease-out: cubic-bezier(0.16, 1, 0.3, 1);");
    expect(css).toContain("--ease-move: cubic-bezier(0.4, 0, 0.2, 1);");
  });

  it("scales the radii from the base radius", () => {
    expect(css).toContain("--radius-lg: var(--radius);");
    expect(css).toContain("--radius-xl: calc(var(--radius) * 1.5);");
  });

  it("swaps the palette under .dark and keeps the touch override in a media query", () => {
    expect(css).toMatch(/\.dark \{[^}]*--background: rgb\(14 16 20\);[^}]*color-scheme: dark;/u);
    expect(css).toMatch(
      /@media \(pointer: coarse\) \{\n {2}:root \{\n {4}--header-control-h: 2\.75rem;/u,
    );
  });

  it("is deterministic", () => {
    expect(renderTokensCss(tokens)).toBe(css);
  });
});
