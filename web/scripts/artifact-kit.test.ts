// @vitest-environment node
import { existsSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { facesOf, fontFiles, kitCss } from "./artifact-kit.ts";

describe("the artifact kit's CSS", () => {
  it("names Geist's and Geist Mono's Latin faces beside theme.css, each a font file the kit ships", () => {
    const css = kitCss();
    const urls = [...css.matchAll(/url\(\.\/([\w.-]+)\)/gu)].map(([, name]) => name);
    expect(urls.toSorted()).toEqual(
      fontFiles()
        .map((font) => font.name)
        .toSorted(),
    );
    expect(urls).toHaveLength(4);
    expect(css).not.toContain("./files/");
    expect(css).toContain("font-family: 'Geist Variable';");
    expect(css).toContain("font-family: 'Geist Mono Variable';");
    expect(css).toContain("--color-base-100: rgb(251 251 252);");
  });

  it("ships font files that exist", () => {
    for (const font of fontFiles()) {
      expect(existsSync(font.path), font.path).toBe(true);
    }
  });

  it("keeps only the asked faces of a family's stylesheet", () => {
    const css =
      "/* geist-cyrillic-wght-normal */\n@font-face {\n  src: url(./files/geist-cyrillic-wght-normal.woff2);\n}\n" +
      "/* geist-latin-wght-normal */\n@font-face {\n  src: url(./files/geist-latin-wght-normal.woff2);\n}\n";
    expect(facesOf(css, "geist")).toEqual([
      "@font-face {\n  src: url(./geist-latin-wght-normal.woff2);\n}",
    ]);
  });
});
