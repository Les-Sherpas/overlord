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
});
