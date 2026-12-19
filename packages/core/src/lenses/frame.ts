/**
 * The document a lens's HTML is drawn in (`LensBody`): the CSP, the base sheet that makes an
 * unstyled body look like the chat around it, and the script that reports its height to the host. The frame has an
 * opaque origin and reads nothing of the page, so the theme reaches it as literal values written into the sheet.
 */

/**
 * `sandbox="allow-scripts"` alone gives the frame an opaque origin; this CSP closes the network (no `connect-src` and no
 * `font-src`, so `default-src 'none'` applies; images only inline). It comes first, ahead of every style and script.
 */
export const LENS_CSP =
  "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:";

/** The message the frame posts each time its content changes height. */
export const LENS_HEIGHT = "overlord-card-height";
/** The message the host posts to the frame when the theme changes: `sheet` replaces the base sheet. */
export const LENS_THEME = "overlord-card-theme";
/** The id of the base sheet's `<style>` in the frame. */
const SHEET_ID = "overlord-card-base";

/** The theme a lens is drawn with, as the host reads it at the frame's place in the page. */
export type LensTheme = {
  readonly scheme: "light" | "dark";
  /** Every colour token by name (`card-foreground`), its resolved value; the sheet sets each as `--<name>`. */
  readonly colours: Readonly<Record<string, string>>;
  /** The chat's text where the frame sits: CSS values, as computed. */
  readonly text: {
    readonly family: string;
    readonly mono: string;
    readonly size: string;
    readonly leading: string;
  };
};

/**
 * A value that could end the `<style>` it is written into is dropped: the tokens come from the page's stylesheet and
 * from custom themes kept in localStorage, and no colour or font stack holds a `<`.
 */
const safe = (value: string): string | null => {
  const trimmed = value.trim();
  return trimmed === "" || trimmed.includes("<") ? null : trimmed;
};

function declarations(theme: LensTheme): string {
  const lines = [`color-scheme:${theme.scheme}`];
  for (const [name, value] of Object.entries(theme.colours)) {
    const kept = safe(value);
    if (kept !== null) {
      lines.push(`--${name}:${kept}`);
    }
  }
  for (const [name, value] of [
    ["font", theme.text.family],
    ["font-mono", theme.text.mono],
    ["text", theme.text.size],
    ["leading", theme.text.leading],
  ] as const) {
    const kept = safe(value);
    if (kept !== null) {
      lines.push(`--card-${name}:${kept}`);
    }
  }
  return lines.join(";");
}

/**
 * The element rules, every one under `:where()` and in the `lens-base` layer, under the kit's `components` layer
 * (`LENS_KIT_SHEET` orders them): a kit class and any rule of the lens's own sheet win. Colours read the tokens
 * (`var(--card-foreground)`), which a lens may use as well.
 */
const RULES = `@layer lens-base{
:where(html){font-family:var(--card-font,ui-monospace,monospace);font-size:var(--card-text,14px);line-height:var(--card-leading,1.6);color:var(--card-foreground);background:transparent;-webkit-text-size-adjust:100%;overflow-wrap:break-word}
:where(body){margin:0}
:where(body>:first-child){margin-top:0}
:where(body>:last-child){margin-bottom:0}
:where(a){color:var(--reading-link);text-underline-offset:0.2em}
:where(p,ul,ol,dl,blockquote,pre,table,figure){margin:0 0 0.75em}
:where(ul,ol){padding-left:2em}
:where(li){margin:0.25em 0}
:where(li)::marker{color:var(--muted-foreground)}
:where(h1,h2,h3,h4){margin:1.25em 0 0.5em;line-height:1.3;font-weight:600;text-wrap:balance}
:where(h1){font-size:1.375em}
:where(h2){font-size:1.1875em}
:where(h3){font-size:1.0625em}
:where(h4){font-size:1em}
:where(strong,b){font-weight:600}
:where(blockquote){margin-left:0;margin-right:0;padding-left:1em;border-left:3px solid var(--border-strong);color:var(--muted-foreground)}
:where(code,kbd,samp,pre){font-family:var(--card-font-mono,ui-monospace,monospace);font-size:0.9375em}
:where(:not(pre)>code,kbd){padding:0.1em 0.3em;border-radius:4px;background:var(--reading-code)}
:where(pre){padding:0.75em 1em;border-radius:6px;background:var(--reading-code);overflow-x:auto;line-height:1.5}
:where(table){border-collapse:collapse;font-variant-numeric:tabular-nums}
:where(th,td){padding:0.375em 0.75em;border:1px solid var(--border);text-align:start;vertical-align:top}
:where(th){background:var(--muted);font-weight:600}
:where(small){font-size:0.8125em;color:var(--muted-foreground)}
:where(hr){margin:1em 0;border:0;border-top:1px solid var(--border)}
:where(img,svg,video,canvas){max-width:100%;height:auto}
:where(button,input,select,textarea){font:inherit;color:inherit}
::selection{background:var(--selection)}
}`;

/** The base sheet for `theme`: its values on `:root`, then the element rules. */
export function lensBaseSheet(theme: LensTheme): string {
  return `:root{${declarations(theme)}}${RULES}`;
}

/**
 * The frame's own script: posts the document's height at each change of its size (the `<html>` box is as tall as the
 * content, never the frame, so the frame can shrink as well as grow), and takes a new base sheet from its parent only,
 * as text, so a theme change restyles the lens without reloading it.
 */
const FRAME_SCRIPT = `(()=>{const r=document.documentElement;new ResizeObserver(()=>parent.postMessage({kind:"${LENS_HEIGHT}",height:Math.ceil(r.getBoundingClientRect().height)},"*")).observe(r);addEventListener("message",e=>{const d=e.data;if(e.source===parent&&d&&d.kind==="${LENS_THEME}"&&typeof d.sheet==="string"){const s=document.getElementById("${SHEET_ID}");if(s)s.textContent=d.sheet}})})()`;

/**
 * The frame's `srcdoc`: the CSP, the design-system kit (`kit`: its layer order, tokens and classes), the theme's base
 * sheet and the frame's script ahead of the lens's HTML, which the parser puts after them, so a `<style>` of the lens's
 * comes later and wins any tie.
 */
export function lensSrcDoc(html: string, sheet: string, kit: string, bridge?: string): string {
  const extra = bridge === undefined ? "" : `<script>${bridge}</script>`;
  return `<meta http-equiv="Content-Security-Policy" content="${LENS_CSP}"><style>${kit}</style><style id="${SHEET_ID}">${sheet}</style><script>${FRAME_SCRIPT}</script>${extra}${html}`;
}

/** The height a frame's message reports, or null for any other message. */
export function lensHeightOf(data: unknown): number | null {
  if (typeof data !== "object" || data === null) {
    return null;
  }
  const { kind, height } = data as { kind?: unknown; height?: unknown };
  return kind === LENS_HEIGHT &&
    typeof height === "number" &&
    Number.isFinite(height) &&
    height >= 0
    ? height
    : null;
}
