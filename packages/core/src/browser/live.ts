/**
 * The server browser's live view, as pure rules: the frames its WebSocket
 * (`GET /api/browser/tabs/{id}/live`) carries both ways, where a pointer lands on the page, and the tabs grouped by
 * the session that drives them.
 */

import type { BrowserTab } from "@overlord/api/browser/browser";
import { z } from "zod";

const tab = z.object({
  dialog: z
    .object({ defaultPrompt: z.string(), kind: z.string(), message: z.string() })
    .nullish(),
  held: z.boolean(),
  id: z.string(),
  owner: z.string().nullish(),
  title: z.string(),
  url: z.string(),
});

const incoming = z.discriminatedUnion("type", [
  z.object({
    data: z.string(),
    height: z.number().positive(),
    type: z.literal("frame"),
    width: z.number().positive(),
  }),
  z.object({ tab, type: z.literal("state") }),
  z.object({ reason: z.string(), type: z.literal("gone") }),
]);

/** What the socket sends: a JPEG of the page, the tab's facts when they change, or the end of the stream. */
export type LiveMessage = z.infer<typeof incoming>;

/** The message in `text`; null for one that is no JSON or none of the three shapes. */
export function parseLive(text: string): LiveMessage | null {
  try {
    const read = incoming.safeParse(JSON.parse(text));
    return read.success ? read.data : null;
  } catch {
    return null;
  }
}

/** The last frame's JPEG as an image source, and the page's size in CSS pixels it was drawn from. */
export type Frame = {
  readonly src: string;
  readonly width: number;
  readonly height: number;
};

export function frameOf(message: Extract<LiveMessage, { type: "frame" }>): Frame {
  return {
    height: message.height,
    src: `data:image/jpeg;base64,${message.data}`,
    width: message.width,
  };
}

/** CDP's modifier bits. */
export const MODIFIER = { alt: 1, ctrl: 2, meta: 4, shift: 8 } as const;

export type ModifierKeys = {
  readonly altKey: boolean;
  readonly ctrlKey: boolean;
  readonly metaKey: boolean;
  readonly shiftKey: boolean;
};

export function modifiersOf(keys: ModifierKeys): number {
  return (
    (keys.altKey ? MODIFIER.alt : 0) |
    (keys.ctrlKey ? MODIFIER.ctrl : 0) |
    (keys.metaKey ? MODIFIER.meta : 0) |
    (keys.shiftKey ? MODIFIER.shift : 0)
  );
}

export const TAKE = JSON.stringify({ type: "take" });
export const RELEASE = JSON.stringify({ type: "release" });

/** Ends the script the page runs, so a page whose script never yields takes input again. */
export const STOP = JSON.stringify({ type: "stop" });

/** The answer to the page's JavaScript dialog (alert, confirm, prompt, leave-page). */
export function dialogFrame(accept: boolean, promptText?: string): string {
  return JSON.stringify({ accept, promptText, type: "dialog" });
}

/** Where a pointer is on the page, in the page's CSS pixels: the shown image's offset scaled up to the frame's size. */
export function pagePoint(
  shown: {
    readonly left: number;
    readonly top: number;
    readonly width: number;
    readonly height: number;
  },
  page: { readonly width: number; readonly height: number },
  client: { readonly x: number; readonly y: number },
): { readonly x: number; readonly y: number } {
  const scale = (offset: number, shownSize: number, pageSize: number) =>
    shownSize > 0 ? Math.min(pageSize, Math.max(0, (offset / shownSize) * pageSize)) : 0;
  return {
    x: scale(client.x - shown.left, shown.width, page.width),
    y: scale(client.y - shown.top, shown.height, page.height),
  };
}

const BUTTONS = ["left", "middle", "right"] as const;

/** The button a press or release names (DOM `button`: 0 left, 1 middle, 2 right). */
export function buttonOf(button: number): "left" | "middle" | "right" {
  return BUTTONS[button] ?? "left";
}

/** The button held while the pointer moves (DOM `buttons` bitmask), "none" for a hover. */
export function heldButtonOf(buttons: number): "none" | "left" | "middle" | "right" {
  if (buttons & 1) {
    return "left";
  }
  if (buttons & 4) {
    return "middle";
  }
  return buttons & 2 ? "right" : "none";
}

type Point = { readonly x: number; readonly y: number };

export type MouseFrame = {
  readonly event: "mousePressed" | "mouseReleased" | "mouseMoved";
  readonly at: Point;
  readonly button: "none" | "left" | "middle" | "right";
  readonly clickCount: number;
  readonly modifiers: number;
};

export function mouseFrame({ event, at, button, clickCount, modifiers }: MouseFrame): string {
  return JSON.stringify({ button, clickCount, event, modifiers, type: "mouse", x: at.x, y: at.y });
}

/** Pixels a wheel "line" scrolls. */
const LINE_PX = 16;

/** A wheel's delta in pixels, whatever unit the browser reports it in (`deltaMode`: 0 pixels, 1 lines, 2 pages). */
export function wheelPixels(delta: number, mode: number, page: number): number {
  if (mode === 1) {
    return delta * LINE_PX;
  }
  return mode === 2 ? delta * page : delta;
}

export function wheelFrame(at: Point, deltaX: number, deltaY: number, modifiers: number): string {
  return JSON.stringify({ deltaX, deltaY, modifiers, type: "wheel", x: at.x, y: at.y });
}

export type KeyInput = {
  readonly key: string;
  readonly code: string;
  readonly keyCode: number;
  readonly ctrlKey: boolean;
  readonly metaKey: boolean;
} & ModifierKeys;

/** The text a key types: its character, or a newline or tab; none for a shortcut or a key with no character. */
export function typedText(key: KeyInput): string | undefined {
  if (key.ctrlKey || key.metaKey) {
    return undefined;
  }
  if (key.key === "Enter") {
    return "\r";
  }
  if (key.key === "Tab") {
    return "\t";
  }
  return [...key.key].length === 1 ? key.key : undefined;
}

/** A key going down or up, as the socket takes it: a key that types sends its text, any other goes down raw. */
export function keyFrame(event: "down" | "up", key: KeyInput): string {
  const text = event === "down" ? typedText(key) : undefined;
  return JSON.stringify({
    code: key.code,
    event: event === "up" ? "keyUp" : text === undefined ? "rawKeyDown" : "keyDown",
    key: key.key,
    keyCode: key.keyCode,
    modifiers: modifiersOf(key),
    type: "key",
    ...(text === undefined ? {} : { text }),
  });
}

/** Paste: the clipboard's text typed into the page at once. */
export function textFrame(text: string): string {
  return JSON.stringify({ text, type: "text" });
}

/** Whether a key is the paste shortcut, which the browser answers with a paste event instead of a key to forward. */
export function isPasteShortcut(key: KeyInput): boolean {
  return (key.ctrlKey || key.metaKey) && key.key.toLowerCase() === "v";
}

/** The tabs one session drives; `session` is null for the tabs the user opened. */
export type TabGroup = { readonly session: string | null; readonly tabs: readonly BrowserTab[] };

/** `tabs` by their owning session, sessions in name order and the user's own tabs last; each group keeps the tabs' order. */
export function groupByOwner(tabs: readonly BrowserTab[]): readonly TabGroup[] {
  const groups = new Map<string | null, BrowserTab[]>();
  for (const t of tabs) {
    const owner = t.owner ?? null;
    groups.set(owner, [...(groups.get(owner) ?? []), t]);
  }
  return [...groups]
    .sort(([a], [b]) => (a === null ? 1 : b === null ? -1 : a.localeCompare(b)))
    .map(([session, grouped]) => ({ session, tabs: grouped }));
}
