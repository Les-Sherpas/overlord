/**
 * The document a lens's HTML is drawn in (`LensBody`): the CSP, the base sheet that makes an
 * unstyled body look like the chat around it, and the script that reports its height to the host. The frame has an
 * opaque origin and reads nothing of the page, so the theme reaches it as literal values written into the sheet.
 *
 * The frame loads `LENS_FRAME_URL`, never a `srcdoc`: a `srcdoc` (like a `blob:` or `data:` document) inherits the
 * page's CSP, whose `script-src` admits no inline script, so none of the frame's scripts would run (no height report,
 * no bridge, no theme) and the frame would stay at its first height. The shell at that URL is served with
 * `LENS_FRAME_CSP`; it posts `LENS_READY`, the host answers with `LENS_DOCUMENT` carrying `lensDocument(…)`, and the
 * shell writes it over itself (`document.write`), so the lens's document runs under the frame's own CSP.
 */
import type { FrameRect, Picked } from "../artifacts/kit/messages";

/** The lens frame's shell (`web/public/lens-frame.html`), served by overlordd with `LENS_FRAME_CSP`. */
export const LENS_FRAME_URL = "/lens-frame.html";

/**
 * `sandbox="allow-scripts"` alone gives the frame an opaque origin; this CSP closes the network (no `connect-src` and no
 * `font-src`, so `default-src 'none'` applies; images only inline). It comes first, ahead of every style and script.
 * The frame never reaches the network itself: `overlord.fetch` posts to the host, which calls overlordd's egress proxy.
 */
export const LENS_CSP =
  "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:";

/**
 * The header overlordd sends with `LENS_FRAME_URL` (`crates/overlord/src/api/static_files.rs` holds the same text):
 * `LENS_CSP`, opaque even when opened outside a frame (`sandbox allow-scripts`), framed by the app alone.
 */
export const LENS_FRAME_CSP = `sandbox allow-scripts; ${LENS_CSP}; base-uri 'none'; form-action 'none'; frame-ancestors 'self'`;

/** The message the shell posts once it listens: the host answers with `LENS_DOCUMENT`. */
export const LENS_READY = "overlord-lens-ready";
/** The message the host posts to the shell: `html`, the whole document (`lensDocument`), written over the shell. */
export const LENS_DOCUMENT = "overlord-lens-document";

/** The message the frame posts each time its content changes height. */
export const LENS_HEIGHT = "overlord-card-height";
/** The message the frame posts when the user opens one of its pictures: `src` (a raster `data:` URI) and `name`. */
export const LENS_IMAGE = "overlord-lens-image";
/**
 * The message the frame posts for a wheel turn or a trackpad swipe nothing in it can use: `deltaX`, `deltaY` and
 * `deltaMode` as the browser gave them (pixels, lines or pages; a page is the host scroller's, not the frame's). The host scrolls what holds the frame (`LensBody`): the frame is as tall as its content, so a turn over it
 * would otherwise end in the frame and the chat would stop under the pointer.
 */
export const LENS_WHEEL = "overlord-lens-wheel";
/** The message the host posts to the frame when the theme changes: `sheet` replaces the base sheet. */
export const LENS_THEME = "overlord-card-theme";
/** The id of the base sheet's `<style>` in the frame. */
const SHEET_ID = "overlord-card-base";
/**
 * The message the host posts to a frame drawn with the picker (`lensDocument(…, { annotate: true })`): `on`, whether
 * the user is annotating it. While on, the frame outlines the hovered element and reports a click on it (`LENS_ELEMENT`).
 */
export const LENS_ANNOTATE = "overlord-lens-annotate";
/** The message the picker posts for an element clicked while annotating: a `Picked`, in the frame's viewport. */
export const LENS_ELEMENT = "overlord-lens-element";
/**
 * The message the frame posts for a plain click on its content (`OPEN_SCRIPT`): the user asks to see the lens full
 * screen. A host that has a full-screen view opens it (`LensBody`'s `onOpen`); any other ignores it.
 */
export const LENS_OPEN = "overlord-lens-open";
/**
 * The message the frame posts for an Esc nothing in the lens took (`defaultPrevented`): a keydown in the frame never
 * reaches the page, so a host drawn in a dialog closes it on this (`LensBody`'s `onEscape`).
 */
export const LENS_ESCAPE = "overlord-lens-escape";
/**
 * What a click inside a lens leaves to the lens: links, form controls, anything focusable or carrying a widget role or an
 * inline click handler. A click on or inside one of these never opens the full-screen view.
 */
const LENS_INTERACTIVE =
  "a[href],area[href],button,input,select,textarea,label,summary,details,option,audio,video,iframe,[contenteditable]:not([contenteditable=false]),[tabindex],[onclick],[role=button],[role=link],[role=checkbox],[role=radio],[role=switch],[role=tab],[role=menuitem],[role=option],[role=slider],[role=textbox],[role=combobox],[role=spinbutton]";
/** How far (CSS px) the pointer may travel between press and release for a click to still count as a plain click. */
const LENS_CLICK_SLOP = 4;
/** How long a click waits for a second press (a double or triple click selects a word or line) before it counts as a plain click. */
const LENS_DOUBLE_CLICK_MS = 300;

/**
 * The frame's open-on-click script, in every lens document: a primary-button click the lens left alone (not
 * `defaultPrevented`, not stopped before it bubbled to the window) on a part that is not interactive (`LENS_INTERACTIVE`,
 * nor under a pointer cursor, which a lens's own clickable `<div>` sets) posts `LENS_OPEN`, unless the press moved past
 * `LENS_CLICK_SLOP`, left a text selection (a selection drag) or is followed by another press within `LENS_DOUBLE_CLICK_MS` (a double click). A click with no press before it (the keyboard's Enter on
 * a button) is never one. An Esc the lens left alone posts `LENS_ESCAPE`. It reaches nothing but its parent.
 */
export const OPEN_SCRIPT = `(()=>{
let down=null;
let wait=0;
addEventListener("pointerdown",e=>{clearTimeout(wait);down=e.isPrimary&&e.button===0?{x:e.clientX,y:e.clientY}:null},true);
addEventListener("click",e=>{const d=down;down=null;if(e.defaultPrevented||e.button!==0||e.detail>1||d===null||Math.hypot(e.clientX-d.x,e.clientY-d.y)>${LENS_CLICK_SLOP})return;const t=e.target instanceof Element?e.target:e.target&&e.target.parentElement;if(!t||t.closest(${JSON.stringify(LENS_INTERACTIVE)})||getComputedStyle(t).cursor==="pointer")return;wait=setTimeout(()=>{const s=getSelection();if(s!==null&&!s.isCollapsed&&s.toString()!=="")return;parent.postMessage({kind:"${LENS_OPEN}"},"*")},${LENS_DOUBLE_CLICK_MS})});
addEventListener("keydown",e=>{if(e.key==="Escape"&&!e.defaultPrevented)parent.postMessage({kind:"${LENS_ESCAPE}"},"*")});
})();`;
/** The most characters of an element's words the picker reports. */
const PICKED_TEXT_MAX = 2000;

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
 *
 * The one `!important` rule, `overscroll-behavior:auto` on every element, keeps the chat's wheel and swipe alive over a
 * lens: the frame is as tall as its content, so nothing in it scrolls vertically, and a scroller that sets
 * `overscroll-behavior:contain` (the kit's `.ov-card-body`, a lens's own pane) still ends the scroll chain in the
 * frame, where the wheel never reaches the page. An important declaration of an earlier layer beats every other, the
 * lens's own style and its inline styles included. A pane that does scroll keeps its place and hands the gesture to
 * the page at its edges, like any nested scroller.
 */
const RULES = `@layer lens-base{
:where(html){font-family:var(--card-font,ui-monospace,monospace);font-size:var(--card-text,14px);line-height:var(--card-leading,1.6);color:var(--card-foreground);background:transparent;-webkit-text-size-adjust:100%;overflow-wrap:break-word;overflow:hidden}
:where(body){margin:0;overflow-x:auto}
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
:where(img[data-lens-open]){cursor:zoom-in}
:where(img[data-lens-open]:focus-visible){outline:2px solid var(--ring);outline-offset:2px}
:where(button,input,select,textarea){font:inherit;color:inherit}
::selection{background:var(--selection)}
*{overscroll-behavior:auto!important}
}`;

/** The base sheet for `theme`: its values on `:root`, then the element rules. */
export function lensBaseSheet(theme: LensTheme): string {
  return `:root{${declarations(theme)}}${RULES}`;
}

/** The pictures the host opens full size: raster `data:` URIs only. An SVG document could run script once the viewer opens it in a tab of the app's origin. */
const OPENABLE_IMAGE = /^data:image\/(?:png|jpeg|gif|webp|avif);/u;

/**
 * The frame's own script. It posts the document's height at each change of its size: the `<html>` box is as tall as
 * the content, never the frame, and the frame never scrolls (`overflow:hidden` on `<html>`, so no scrollbar takes width
 * and feeds back into the height), so the frame can shrink as well as grow; a picture or a font that loads late resizes
 * the box and is reported too. It makes each raster `data:` picture a button (`data-lens-open`, focusable, Enter or
 * Space or a click) that posts it to the host, which opens it full size. It takes a new base sheet from its parent only,
 * as text, so a theme change restyles the lens without reloading it. A wheel turn that no scroller under the pointer can
 * use (none, or one at its edge) is cancelled and posted to the host (`LENS_WHEEL`), whose chat then scrolls as if the
 * pointer were beside the frame; a wide table or a pane with room left takes the turn itself. Only a cancelable turn is
 * forwarded: the browser makes the later turns of a scroll sequence uncancelable and chains them to the page itself,
 * so forwarding those too would scroll the page twice.
 */
const FRAME_SCRIPT = `(()=>{const r=document.documentElement;new ResizeObserver(()=>parent.postMessage({kind:"${LENS_HEIGHT}",height:Math.ceil(r.getBoundingClientRect().height)},"*")).observe(r);const ok=${OPENABLE_IMAGE.toString()};const mark=()=>{for(const i of document.images){if(!i.hasAttribute("data-lens-open")&&ok.test(i.currentSrc||i.src)){i.setAttribute("data-lens-open","");i.tabIndex=0;i.setAttribute("role","button");i.setAttribute("aria-label","Open "+(i.alt||"the picture")+" full size")}}};new MutationObserver(mark).observe(r,{childList:true,subtree:true,attributes:true,attributeFilter:["src"]});const open=e=>{const i=e.target instanceof Element?e.target.closest("img[data-lens-open]"):null;if(!i)return;if(e.type==="keydown"&&e.key!=="Enter"&&e.key!==" ")return;e.preventDefault();parent.postMessage({kind:"${LENS_IMAGE}",src:i.currentSrc||i.src,name:i.alt||"Picture"},"*")};addEventListener("click",open);addEventListener("keydown",open);const room=(el,dx,dy)=>{const s=getComputedStyle(el);const y=dy!==0&&/auto|scroll/.test(s.overflowY)&&(dy<0?el.scrollTop>0:el.scrollTop+el.clientHeight<el.scrollHeight-1);const x=dx!==0&&/auto|scroll/.test(s.overflowX)&&(dx<0?el.scrollLeft>0:el.scrollLeft+el.clientWidth<el.scrollWidth-1);return x||y};addEventListener("wheel",e=>{if(e.ctrlKey||!e.cancelable||e.defaultPrevented)return;for(let n=e.target;n instanceof Element;n=n.parentElement){if(room(n,e.deltaX,e.deltaY))return}e.preventDefault();parent.postMessage({kind:"${LENS_WHEEL}",deltaX:e.deltaX,deltaY:e.deltaY,deltaMode:e.deltaMode},"*")},{passive:false});addEventListener("message",e=>{const d=e.data;if(e.source===parent&&d&&d.kind==="${LENS_THEME}"&&typeof d.sheet==="string"){const s=document.getElementById("${SHEET_ID}");if(s)s.textContent=d.sheet}})})()`;

/**
 * The frame's document, posted to the shell (`LENS_DOCUMENT`): the CSP, the design-system kit (`kit`: its layer order,
 * tokens and classes), the theme's base sheet and the frame's script ahead of the lens's HTML, which the parser puts
 * after them, so a `<style>` of the lens's comes later and wins any tie.
 */
export function lensDocument(
  html: string,
  sheet: string,
  kit: string,
  {
    bridge,
    annotate = false,
  }: { readonly bridge?: string | undefined; readonly annotate?: boolean } = {},
): string {
  const extra = bridge === undefined ? "" : `<script>${bridge}</script>`;
  const picker = annotate ? `<script>${PICKER_SCRIPT}</script>` : "";
  return `<meta http-equiv="Content-Security-Policy" content="${LENS_CSP}"><style>${kit}</style><style id="${SHEET_ID}">${sheet}</style><script>${FRAME_SCRIPT}</script><script>${OPEN_SCRIPT}</script>${extra}${picker}${html}`;
}

/**
 * The picker, in a frame drawn with `annotate`: off until its parent posts `LENS_ANNOTATE` with `on: true`. While on, the
 * page shows a crosshair cursor, the hovered element is outlined (its own inline outline put back after), presses and
 * double clicks do nothing, and a click is swallowed (`preventDefault`, `stopPropagation`) and posted to the parent as
 * `LENS_ELEMENT`: the element's box in the frame's viewport, its shortest unique selector (its unique `#id`, else
 * `tag:nth-of-type` steps up to one, as the artifact bridge's `selectorOf`), its tag and its words (no script or style
 * text, at most `PICKED_TEXT_MAX` characters). It reaches nothing but its parent: the frame's CSP is unchanged.
 */
const PICKER_SCRIPT = `(()=>{
let on=false,hovered=null,cursor=null;
const unique=s=>{try{return document.querySelectorAll(s).length===1}catch{return false}};
const step=el=>{const t=el.localName;const same=[...(el.parentElement?el.parentElement.children:[])].filter(c=>c.localName===t);return same.length>1?t+":nth-of-type("+(same.indexOf(el)+1)+")":t};
const selectorOf=el=>{if(el===document.documentElement)return "html";const steps=[];for(let n=el;n!==null;n=n.parentElement){if(n.id!==""){const id="#"+CSS.escape(n.id);if(unique(id))return [id,...steps].join(" > ")}steps.unshift(step(n));const path=steps.join(" > ");if(unique(path))return path}return steps.join(" > ")};
const textOf=el=>{const w=document.createTreeWalker(el,NodeFilter.SHOW_TEXT);let t="";for(let n=w.nextNode();n!==null&&t.length<=${PICKED_TEXT_MAX};n=w.nextNode()){if(!n.parentElement||!n.parentElement.closest("script, style, noscript, template"))t+=(" "+n.textContent).replace(/\\s+/g," ")}return t.trim().slice(0,${PICKED_TEXT_MAX})};
const unhover=()=>{if(hovered!==null){hovered.el.style.outline=hovered.outline;hovered=null}};
const styled=t=>t instanceof HTMLElement||t instanceof SVGElement;
addEventListener("message",e=>{if(e.source!==parent||!e.data||e.data.kind!=="${LENS_ANNOTATE}")return;on=e.data.on===true;if(on&&cursor===null){cursor=document.createElement("style");cursor.textContent="*{cursor:crosshair !important}";document.head.append(cursor)}else if(!on&&cursor!==null){cursor.remove();cursor=null}if(!on)unhover()});
document.addEventListener("mouseover",e=>{if(on&&styled(e.target)){unhover();hovered={el:e.target,outline:e.target.style.outline};e.target.style.outline="2px solid var(--primary, currentColor)"}},true);
document.addEventListener("mouseout",e=>{if(on&&hovered!==null&&hovered.el===e.target)unhover()},true);
for(const type of ["pointerdown","mousedown","auxclick","dblclick","submit"])document.addEventListener(type,e=>{if(on){e.preventDefault();e.stopPropagation()}},true);
document.addEventListener("click",e=>{if(!on||!(e.target instanceof Element))return;e.preventDefault();e.stopPropagation();const el=e.target;const b=el.getBoundingClientRect();parent.postMessage({kind:"${LENS_ELEMENT}",rect:{height:b.height,width:b.width,x:b.x,y:b.y},selector:selectorOf(el),tag:el.localName,text:textOf(el)},"*")},true);
})();`;

const isFiniteNumber = (value: unknown): value is number =>
  typeof value === "number" && Number.isFinite(value);

function frameRectOf(value: unknown): FrameRect | null {
  if (typeof value !== "object" || value === null) {
    return null;
  }
  const { height, width, x, y } = value as Record<string, unknown>;
  return isFiniteNumber(height) && isFiniteNumber(width) && isFiniteNumber(x) && isFiniteNumber(y)
    ? { height, width, x, y }
    : null;
}

/** The element a frame's picker reports (`LENS_ELEMENT`), or null for any other or malformed message. */
export function lensElementOf(data: unknown): Picked | null {
  if (typeof data !== "object" || data === null) {
    return null;
  }
  const { kind, rect, selector, tag, text } = data as Record<string, unknown>;
  const box = frameRectOf(rect);
  if (
    kind !== LENS_ELEMENT ||
    box === null ||
    typeof selector !== "string" ||
    selector === "" ||
    typeof tag !== "string" ||
    typeof text !== "string"
  ) {
    return null;
  }
  return { rect: box, selector, tag, text: text.slice(0, PICKED_TEXT_MAX) };
}

/** The picture a frame's message asks the host to open full size, or null for any other message or a non-raster URI. */
export function lensImageOf(data: unknown): { readonly src: string; readonly name: string } | null {
  if (typeof data !== "object" || data === null) {
    return null;
  }
  const { kind, src, name } = data as { kind?: unknown; src?: unknown; name?: unknown };
  if (kind !== LENS_IMAGE || typeof src !== "string" || !OPENABLE_IMAGE.test(src)) {
    return null;
  }
  return { name: typeof name === "string" && name.trim() !== "" ? name.trim() : "Picture", src };
}

/** Height changes a frame may make within `LENS_LOOP_WINDOW_MS` before its host stops following it. */
export const LENS_LOOP_LIMIT = 40;
export const LENS_LOOP_WINDOW_MS = 1000;

/**
 * The host's guard against a resize loop: content sized on the frame's viewport (`100vh`, a lens sheet that turns the
 * scrollbar back on) grows each time the host grows the frame. A real lens changes height a few times (pictures, fonts,
 * a script's new rows); past `LENS_LOOP_LIMIT` changes within `LENS_LOOP_WINDOW_MS` the guard answers false for good and
 * the host keeps the height it had. Call it with each change's time; a new document needs a new guard.
 */
export function lensLoopGuard(
  limit: number = LENS_LOOP_LIMIT,
  windowMs: number = LENS_LOOP_WINDOW_MS,
): (now: number) => boolean {
  let changes: number[] = [];
  let tripped = false;
  return (now) => {
    if (tripped) {
      return false;
    }
    changes = changes.filter((at) => now - at < windowMs);
    changes.push(now);
    tripped = changes.length > limit;
    return !tripped;
  };
}

/** Whether a frame's message is its `LENS_OPEN`: a plain click on the lens. */
export function isLensOpen(data: unknown): boolean {
  return typeof data === "object" && data !== null && "kind" in data && data.kind === LENS_OPEN;
}

/** Whether a frame's message is its `LENS_ESCAPE`: an Esc the lens left alone. */
export function isLensEscape(data: unknown): boolean {
  return typeof data === "object" && data !== null && "kind" in data && data.kind === LENS_ESCAPE;
}

/** Whether a frame's message is the shell's `LENS_READY`. */
export function isLensReady(data: unknown): boolean {
  return typeof data === "object" && data !== null && "kind" in data && data.kind === LENS_READY;
}

/** A wheel turn's unit, as `WheelEvent.deltaMode` names it. */
export type LensWheelMode = "pixel" | "line" | "page";
const WHEEL_MODES: readonly LensWheelMode[] = ["pixel", "line", "page"];

/** The wheel turn a frame's message hands to the host, or null for any other or malformed message. */
export function lensWheelOf(
  data: unknown,
): { readonly dx: number; readonly dy: number; readonly mode: LensWheelMode } | null {
  if (typeof data !== "object" || data === null) {
    return null;
  }
  const { kind, deltaX, deltaY, deltaMode } = data as Record<string, unknown>;
  const mode = typeof deltaMode === "number" ? WHEEL_MODES[deltaMode] : undefined;
  return kind === LENS_WHEEL &&
    isFiniteNumber(deltaX) &&
    isFiniteNumber(deltaY) &&
    mode !== undefined
    ? { dx: deltaX, dy: deltaY, mode }
    : null;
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
