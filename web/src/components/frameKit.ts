/**
 * What both kits a sandboxed page loads (an artifact's bridge, a plugin's kit) do alike at the frame's trust boundary:
 * trust a message only from the parent window, set the scheme on the root, and hand the app's shortcuts to the parent.
 * Each kit keeps its own message vocabulary around these. Imported relatively by the kits: their builds run without
 * the app's path aliases.
 */
import { isAppShortcut, SCHEME_ATTRIBUTE } from "@overlord/core/artifacts/kit/messages";

/** A key the frame hands the parent: the fields the app's shortcut check reads. */
export type ForwardedKey = {
  readonly altKey: boolean;
  readonly code: string;
  readonly ctrlKey: boolean;
  readonly key: string;
  readonly metaKey: boolean;
  readonly shiftKey: boolean;
};

/** The message's data when `parent` sent it and it is an object; null for anything else or from anyone else. */
export function fromParent(event: MessageEvent, parent: Window): Record<string, unknown> | null {
  const data: unknown = event.data;
  return event.source === parent && typeof data === "object" && data !== null
    ? (data as Record<string, unknown>)
    : null;
}

/** Sets the page's scheme on its root, as the theme's CSS reads it. */
export function setSchemeAttribute(doc: Document, scheme: "dark" | "light"): void {
  doc.documentElement.setAttribute(SCHEME_ATTRIBUTE, scheme);
}

/**
 * Hands Escape and the dock's fold shortcut, pressed in the frame, to `send`: a key pressed in the frame never reaches
 * the app. Listens in the capture phase, so the page's own handlers cannot swallow them first.
 */
export function forwardAppShortcuts(
  doc: Document,
  signal: AbortSignal,
  send: (key: ForwardedKey) => void,
): void {
  doc.addEventListener(
    "keydown",
    (event) => {
      if (isAppShortcut(event)) {
        const { altKey, code, ctrlKey, key, metaKey, shiftKey } = event;
        send({ altKey, code, ctrlKey, key, metaKey, shiftKey });
      }
    },
    { capture: true, signal },
  );
}
