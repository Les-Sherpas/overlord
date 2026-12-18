/**
 * `virtual:lens-kit-sheet`: the design-system kit a lens frame inlines (`src/features/lenses/lensKit.ts`), read from
 * `tokens.css` and `kit/kit.css` by node, so dev, build and the unit tests get the stylesheet's text as written (a
 * `?raw` CSS import comes back empty under the test runner's CSS handling).
 */
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";
import { kitTokensCss } from "./src/kit/kitTokens.ts";

const ID = "virtual:lens-kit-sheet";
const RESOLVED = `\0${ID}`;
const TOKENS_CSS = fileURLToPath(new URL("src/tokens.css", import.meta.url));
const KIT_CSS = fileURLToPath(new URL("src/kit/kit.css", import.meta.url));

/** The kit's tokens and classes, as one stylesheet's text. */
export function lensKitCss(): string {
  return `${kitTokensCss(readFileSync(TOKENS_CSS, "utf8"))}${readFileSync(KIT_CSS, "utf8")}`;
}

export function lensKitPlugin(): Plugin {
  return {
    load(id) {
      if (id !== RESOLVED) {
        return null;
      }
      this.addWatchFile(TOKENS_CSS);
      this.addWatchFile(KIT_CSS);
      return `export default ${JSON.stringify(lensKitCss())};`;
    },
    name: "overlord-lens-kit",
    resolveId(id) {
      return id === ID ? RESOLVED : null;
    },
  };
}
