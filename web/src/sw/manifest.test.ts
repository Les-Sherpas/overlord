/**
 * The web app manifest, as an installing browser reads it, and the icons it points at, as they were generated.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import manifest from "../../public/manifest.webmanifest?raw";

type Icon = {
  readonly purpose?: string;
  readonly sizes: string;
  readonly src: string;
  readonly type: string;
};
const parsed = JSON.parse(manifest) as {
  readonly display: string;
  readonly icons: readonly Icon[];
  readonly id: string;
  readonly scope: string;
  readonly shortcuts: readonly { readonly name: string; readonly url: string }[];
  readonly start_url: string;
};

const PUBLIC = join(import.meta.dirname, "..", "..", "public");

/** A PNG's width and height, from its IHDR chunk. */
function pngSize(path: string): string {
  const bytes = readFileSync(join(PUBLIC, path));
  return `${bytes.readUInt32BE(16)}x${bytes.readUInt32BE(20)}`;
}

describe("the web app manifest", () => {
  it("installs as a standalone app over the whole origin", () => {
    expect(parsed).toMatchObject({ display: "standalone", id: "/", scope: "/", start_url: "/" });
  });

  it("has the 192 and 512 icons installers require, and a maskable one", () => {
    const pngs = parsed.icons.filter((icon) => icon.type === "image/png");
    expect(pngs.map((icon) => `${icon.sizes} ${icon.purpose}`)).toEqual([
      "192x192 any",
      "512x512 any",
      "512x512 maskable",
    ]);
  });

  it("points every PNG icon at a file of the size it claims", () => {
    for (const icon of parsed.icons.filter((i) => i.type === "image/png")) {
      expect(pngSize(icon.src), icon.src).toBe(icon.sizes);
    }
    expect(pngSize("icons/apple-touch-icon.png")).toBe("180x180");
  });

  it("offers the Messages and the main session's chat as shortcuts", () => {
    expect(parsed.shortcuts.map((s) => [s.name, s.url])).toEqual([
      ["Messages", "/messages"],
      ["Main session chat", "/"],
    ]);
  });
});
