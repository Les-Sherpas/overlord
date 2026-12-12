/**
 * The Overlord kit an artifact page loads through overlordd's proxy (`/lavish/v/<cap>/_overlord/<file>`, spec §3, §5):
 * `theme.css` (the palette from `artifact-theme.ts`, then Geist's Latin faces) and the font files it names, beside it.
 * The Vite build writes them to `dist/artifact-kit/` (`vite-plugin-artifact-kit.ts`); the fake stack serves them as
 * overlordd would (`e2e/fake/artifact-fixture.ts`). `bridge.js` is built by each of them from `bridge.ts`.
 */
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { renderTheme } from "./artifact-theme.ts";

/** One font file of the kit: its name beside `theme.css`, and where the package keeps it. */
export type KitFont = { readonly name: string; readonly path: string };

const TOKENS_CSS = fileURLToPath(new URL("../src/tokens.css", import.meta.url));
const FAMILIES = ["geist", "geist-mono"] as const;
/** The faces an artifact gets: Latin and Latin Extended, upright, on the variable weight axis. */
const FACES = ["latin", "latin-ext"] as const;
const requireHere = createRequire(import.meta.url);

/** The `@font-face` rules of a family's fontsource stylesheet whose face is one of `FACES`, pointing beside theme.css. */
export function facesOf(css: string, family: string): string[] {
  const wanted = new Set(FACES.map((face) => `${family}-${face}-wght-normal`));
  return [...css.matchAll(/\/\* ([\w-]+) \*\/\s*(@font-face \{[^}]*\})/gu)]
    .filter(([, face = ""]) => wanted.has(face))
    .map(([, , rule = ""]) => rule.replaceAll("url(./files/", "url(./"));
}

/** `@fontsource-variable/<family>`'s folder. */
function packageDir(family: string): string {
  return dirname(requireHere.resolve(`@fontsource-variable/${family}`));
}

/** The `@font-face` rules of the kit's faces, each pointing beside the stylesheet that holds them. */
export function faceCss(): string {
  return FAMILIES.flatMap((family) =>
    facesOf(readFileSync(join(packageDir(family), "index.css"), "utf8"), family),
  ).join("\n\n");
}

/** `theme.css`: the palette, then the faces. */
export function kitCss(): string {
  return `${renderTheme(readFileSync(TOKENS_CSS, "utf8"))}\n${faceCss()}\n`;
}

/** The font files `kitCss` names. */
export function fontFiles(): readonly KitFont[] {
  return FAMILIES.flatMap((family) =>
    FACES.map((face) => {
      const name = `${family}-${face}-wght-normal.woff2`;
      return { name, path: join(packageDir(family), "files", name) };
    }),
  );
}
