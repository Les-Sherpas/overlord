// @vitest-environment node
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { fontFiles } from "./artifact-kit.ts";
import { pluginCss } from "./plugin-kit.ts";

describe("the plugin kit's CSS", () => {
  it("names each font file the kit ships beside it, and sets no colour of its own", () => {
    const css = pluginCss();
    const urls = [...css.matchAll(/url\(\.\/([\w.-]+)\)/gu)].map(([, name]) => name);
    expect(urls.toSorted()).toEqual(
      fontFiles()
        .map((font) => font.name)
        .toSorted(),
    );
    expect(css).not.toMatch(/#[0-9a-f]{3,8}\b|rgb\(|oklch\(/u);
    expect(css).toContain("var(--card)");
  });

  it("declares the tokens beyond colour and the components the dashboard's cards draw with", () => {
    const css = pluginCss();
    for (const token of [
      "--font-mono",
      "--text-xs",
      "--text-xs--line-height",
      "--spacing",
      "--radius-sm",
      "--type-scale",
    ]) {
      expect(css).toContain(`${token}:`);
    }
    for (const rule of [
      ".ov-card",
      ".ov-stat-count",
      ".ov-bar-part",
      ".ov-legend",
      ".ov-row",
      ".ov-badge",
    ]) {
      expect(css).toContain(rule);
    }
    expect(css).not.toContain("--color-");
  });

  it("sets no font size or family of its own in the components, only the tokens'", () => {
    const kit = readFileSync(fileURLToPath(new URL("../src/kit/kit.css", import.meta.url)), "utf8");
    const declarations = kit.replace(/\/\*[\s\S]*?\*\//gu, "");
    expect(declarations).not.toMatch(/font-family:\s*(?!var\(--font-)\S/u);
    expect(declarations).not.toMatch(/font-size:\s*(?!var\(--text-)\S/u);
  });
});
