/**
 * Overlord's own messages between the viewer and the bridge it injects into an artifact page (spec §4, §5): one list
 * for both sides. Lavish's message types are `../lavishProtocol.ts`'s alone.
 */

/** The app's colour scheme, as the frame is told it. */
export type Scheme = "light" | "dark";

/** Viewer → bridge: `{scheme}`, on load and at each theme change. */
export const SCHEME = "overlord:scheme";
/** Viewer → bridge: `{on}`, Cite element switched on or off. */
export const CITE_ELEMENT = "overlord:citeElement";
/**
 * Viewer → bridge: `{on}`, the review is over (ended or archived): the page stays readable (it scrolls, its text
 * selects) but its forms take no input. The frame itself is never inert for it, since an inert frame does not scroll.
 */
export const READ_ONLY = "overlord:readOnly";
/** Viewer → bridge: `{}`, a citation was made or dropped: the page's selection goes. */
export const CLEAR_SELECTION = "overlord:clearSelection";
/** Bridge → viewer: a text selection, as `Picked`. */
export const SELECTION = "overlord:selection";
/** Bridge → viewer: an element clicked while Cite element is on, as `Picked`. */
export const ELEMENT = "overlord:element";
/** Bridge → viewer: `{}`, the page's selection went (a click, a key), so its Cite button goes. */
export const UNSELECT = "overlord:unselect";
/** Bridge → viewer: posted once as the bridge starts: the page loaded through the proxy, with its token. */
export const READY = "overlord:ready";
/** Bridge → viewer: a key the page swallows that the app's own shortcuts need (Escape, the dock's fold), as `FrameKey`. */
export const KEY = "overlord:key";

/** The page root's attribute the theme's dark block keys on. */
export const SCHEME_ATTRIBUTE = "data-overlord-scheme";

/** A box in the frame's viewport, in CSS pixels. */
export type FrameRect = {
  readonly height: number;
  readonly width: number;
  readonly x: number;
  readonly y: number;
};

/** What the bridge reports of a selection or an element: where it is, what it says, and its selector. */
export type Picked = {
  readonly rect: FrameRect;
  readonly selector: string;
  readonly tag: string;
  readonly text: string;
};

/** The key a `KEY` message carries: the fields of a `KeyboardEvent` the app's shortcuts read. */
export type FrameKey = {
  readonly altKey: boolean;
  readonly code: string;
  readonly ctrlKey: boolean;
  readonly key: string;
  readonly metaKey: boolean;
  readonly shiftKey: boolean;
};

/** Whether `key` is one the viewer hands to the app: Escape, and the dock's fold (Alt with Cmd or Ctrl, B). */
export function isAppShortcut(
  key: Pick<FrameKey, "altKey" | "code" | "ctrlKey" | "key" | "metaKey">,
): boolean {
  return (
    key.key === "Escape" || (key.code === "KeyB" && key.altKey && (key.metaKey || key.ctrlKey))
  );
}
