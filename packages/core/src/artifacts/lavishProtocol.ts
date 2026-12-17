/**
 * The browser half of the lavish adapter (spec D10, §7): every lavish postMessage type the viewer reads or sends (and,
 * through the same checks, the bridge's reports), and how a message from an artifact frame is accepted. lavish-axi 0.1.100's SDK (`createArtifactSdk` in its `dist/cli.mjs`)
 * posts `{type, ...payload, artifact_load_token}` to its parent with target `*`; a message counts only when it comes
 * from the frame's own window and carries the load token of the frame's current `src`. No other module names a lavish
 * type; the bridge's own are `kit/messages.ts`'s, read here since they come through the same window.
 */
import { z } from "zod";
import {
  type CITE_ELEMENT,
  type CLEAR_SELECTION,
  ELEMENT,
  KEY,
  type READ_ONLY,
  READY,
  type SCHEME,
  type Scheme,
  SELECTION,
  UNSELECT,
} from "./kit/messages";

/** SDK → viewer: `{title?, icon?}`, what the page gave `window.lavish.setDocumentMeta`. */
export const DOCUMENT_META = "lavish:documentMeta";
/** SDK → viewer: `{enabled}`, posted once as the SDK starts. */
export const ANNOTATION_MODE = "lavish:annotationMode";
/** SDK → viewer: `{x, y}`, the page's scroll, at most once an animation frame. */
export const SCROLL = "lavish:scroll";
/** Viewer → SDK: `{enabled}`; false switches lavish's own annotation card and hover outline off. */
export const SET_ANNOTATION_MODE = "lavish:setAnnotationMode";
/** Viewer → SDK: `{x, y}`, scrolls the page there. */
export const RESTORE_SCROLL = "lavish:restoreScroll";
/** SDK → viewer: `{prompt: {uid, selector, tag, text, prompt, …}}`, a form's answer (`window.lavish.queuePrompt`). */
export const QUEUE_PROMPT = "lavish:queuePrompt";
/** SDK → viewer: no payload, the page asks for the queued answers to go (`window.lavish.sendQueuedPrompts`). */
export const SEND_QUEUED_PROMPTS = "lavish:sendQueuedPrompts";
/** Viewer → SDK: `{selector}`, scrolls to the element and marks it for a moment. */
export const REVEAL_ELEMENT = "lavish:revealElement";

/** Every lavish type this module reads or sends: the contract test holds each to the pinned SDK's recorded list. */
export const LAVISH_TYPES: readonly string[] = [
  ANNOTATION_MODE,
  DOCUMENT_META,
  QUEUE_PROMPT,
  RESTORE_SCROLL,
  REVEAL_ELEMENT,
  SCROLL,
  SEND_QUEUED_PROMPTS,
  SET_ANNOTATION_MODE,
];

const envelope = z.looseObject({ artifact_load_token: z.string(), type: z.string() });

const rect = z.looseObject({ height: z.number(), width: z.number(), x: z.number(), y: z.number() });
const picked = { rect, selector: z.string(), tag: z.string(), text: z.string() };

const fromFrame = z.discriminatedUnion("type", [
  z.looseObject({ title: z.string().nullable().optional(), type: z.literal(DOCUMENT_META) }),
  z.looseObject({ enabled: z.boolean(), type: z.literal(ANNOTATION_MODE) }),
  z.looseObject({ type: z.literal(SCROLL), x: z.number(), y: z.number() }),
  z.looseObject({
    prompt: z.looseObject({
      _lavishQueueKey: z.string().optional(),
      prompt: z.string(),
      selector: z.string().optional(),
      tag: z.string().optional(),
      text: z.string().optional(),
    }),
    type: z.literal(QUEUE_PROMPT),
  }),
  z.looseObject({ type: z.literal(SEND_QUEUED_PROMPTS) }),
  // The bridge's, which shares the frame's window and its token.
  z.looseObject({ type: z.literal(READY) }),
  z.looseObject({ ...picked, type: z.literal(SELECTION) }),
  z.looseObject({ ...picked, type: z.literal(ELEMENT) }),
  z.looseObject({ type: z.literal(UNSELECT) }),
  z.looseObject({
    altKey: z.boolean(),
    code: z.string(),
    ctrlKey: z.boolean(),
    key: z.string(),
    metaKey: z.boolean(),
    shiftKey: z.boolean(),
    type: z.literal(KEY),
  }),
]);

/** A message of the frame's the viewer acts on. */
export type FrameMessage = z.infer<typeof fromFrame>;

/** The two fields of a window's `message` event the viewer reads: who posted it and what. */
export type IncomingMessage = { readonly data: unknown; readonly source: unknown };

/** A frame's window, as far as the viewer talks to it. */
export type FrameWindow = {
  readonly postMessage: (message: unknown, targetOrigin: string) => void;
};

/** `event` as a message of the frame `frame`, whose current load token is `token`; null for anything else. */
export function readFrameMessage(
  event: IncomingMessage,
  frame: FrameWindow | null,
  token: string,
): FrameMessage | null {
  if (frame === null || event.source !== frame) {
    return null;
  }
  const head = envelope.safeParse(event.data);
  if (!head.success || head.data.artifact_load_token !== token) {
    return null;
  }
  const read = fromFrame.safeParse(event.data);
  return read.success ? read.data : null;
}

/** What the viewer posts to the frame: its scheme, Cite element and read-only (to the bridge), and lavish's own controls. */
export type ToFrame =
  | { readonly scheme: Scheme; readonly type: typeof SCHEME }
  | { readonly enabled: boolean; readonly type: typeof SET_ANNOTATION_MODE }
  | { readonly type: typeof RESTORE_SCROLL; readonly x: number; readonly y: number }
  | { readonly selector: string; readonly type: typeof REVEAL_ELEMENT }
  | { readonly on: boolean; readonly type: typeof CITE_ELEMENT }
  | { readonly on: boolean; readonly type: typeof READ_ONLY }
  | { readonly type: typeof CLEAR_SELECTION };

/** Posts `message` to the frame's window: an opaque origin, so the target is `*`. */
export function postToFrame(frame: FrameWindow | null, message: ToFrame): void {
  frame?.postMessage(message, "*");
}

/** The load token a frame's `src` carries; empty when it carries none. */
export function frameToken(src: string): string {
  return new URL(src, "http://frame.invalid").searchParams.get("artifact_load_token") ?? "";
}
