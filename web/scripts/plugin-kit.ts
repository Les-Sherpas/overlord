/**
 * The stylesheet a plugin screen's page loads through overlordd (`/plugins/v/<cap>/_overlord/plugin.css`, README
 * section 3): a base reset and Geist's Latin faces, with the font files beside it (`artifact-kit.ts`'s). The colours
 * are not here: the kit sets each `--<token>` from the host's `init` and `theme` frames, so one stylesheet serves
 * every theme and scheme.
 */
import { faceCss } from "./artifact-kit.ts";

const BASE = `*,
*::before,
*::after {
  box-sizing: border-box;
}

html {
  font-family: var(--font-sans, "Geist Variable", ui-sans-serif, system-ui, sans-serif);
  font-size: 14px;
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
  font-family: var(--font-mono, "Geist Mono Variable", ui-monospace, monospace);
}

:focus-visible {
  outline: 2px solid var(--ring);
  outline-offset: 2px;
}
`;

/** `plugin.css`: the base reset, then the faces. */
export function pluginCss(): string {
  return `${BASE}\n${faceCss()}\n`;
}
