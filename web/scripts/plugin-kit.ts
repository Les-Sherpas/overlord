/**
 * The stylesheet a plugin screen's page loads through overlordd (`/plugins/v/<cap>/_overlord/plugin.css`, README
 * section 3): a base reset and Geist's Latin faces, with the font files beside it (`artifact-kit.ts`'s). The colours
 * are not here: the kit sets each `--<token>` from the host's `init` and `theme` frames, so one stylesheet serves
 * every theme and scheme.
 */
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { kitTokensCss } from "../src/kit/kitTokens.ts";
import { faceCss } from "./artifact-kit.ts";

const KIT_CSS = fileURLToPath(new URL("../src/kit/kit.css", import.meta.url));
const TOKENS_CSS = fileURLToPath(new URL("../src/tokens.css", import.meta.url));
const BASE = `*,
*::before,
*::after {
  box-sizing: border-box;
}

html {
  font-family: var(--font-mono);
  font-size: 16px;
  font-variant-ligatures: none;
  font-variant-numeric: tabular-nums;
  font-feature-settings: "calt" 0;
  line-height: 1.5;
  -webkit-text-size-adjust: 100%;
}

body {
  margin: 0;
  background: var(--card);
  color: var(--card-foreground);
}

code,
kbd,
pre,
samp {
  font-family: var(--font-mono);
}

:focus-visible {
  outline: 2px solid var(--ring);
  outline-offset: 2px;
}

/* The kit's Cite button (overlordPlugin.citeButton), drawn as the host's own: a ghost button, 24px, 44px on touch; margin-left auto puts it at the right of a flex head. */
.overlord-cite {
  display: inline-flex;
  flex-shrink: 0;
  margin-left: auto;
  align-items: center;
  gap: 0.25rem;
  height: 1.5rem;
  padding: 0 0.5rem;
  border: 1px solid transparent;
  border-radius: 0.5rem;
  background: transparent;
  color: var(--muted-foreground);
  font: inherit;
  font-size: 0.75rem;
  font-weight: 500;
  line-height: 1;
  white-space: nowrap;
  cursor: pointer;
}
.overlord-cite:hover {
  background: var(--muted);
  color: var(--foreground);
}
.overlord-cite[aria-pressed="true"] {
  color: var(--foreground);
}
.overlord-cite[data-refused] {
  color: var(--destructive);
}
.overlord-cite[aria-busy="true"] {
  cursor: progress;
}
.overlord-cite svg {
  width: 0.75rem;
  height: 0.75rem;
}
@media (pointer: coarse) {
  .overlord-cite {
    height: 2.75rem;
    min-width: 2.75rem;
  }
}
`;

/** `plugin.css`: the tokens, the base reset, the kit's components, then the faces. */
export function pluginCss(): string {
  return `${kitTokensCss(readFileSync(TOKENS_CSS, "utf8"))}\n${BASE}\n${readFileSync(KIT_CSS, "utf8")}\n${faceCss()}\n`;
}
