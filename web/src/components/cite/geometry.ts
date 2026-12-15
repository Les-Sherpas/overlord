/**
 * Where a Cite button and its comment field stand over a frame of text: the chat's log (`CiteSelection`) and an
 * artifact's view (`ArtifactCite`) place them alike.
 */

/** The comment field's width, and the most room it takes under or over the selection, in px. */
export const FIELD_WIDTH = 320;
export const FIELD_ROOM = 120;

/** `centre` kept far enough from the frame's edges that a box `size` wide, centred on it, stays inside. */
export function clamp(centre: number, size: number, width: number): number {
  const half = Math.min(size, width - 16) / 2 + 8;
  return Math.min(Math.max(centre, half), width - half);
}

/**
 * The frame's own box, clipping what it holds and letting every pointer through: the Cite button and its comment field
 * follow the text as it scrolls, and never draw past the frame over the header, the composer or the bar around it. Over
 * the navigator (`z-pane-popover` against its `z-float`) and under every overlay (`z-overlay`).
 */
export const CLIP = "pointer-events-none absolute inset-0 z-pane-popover overflow-hidden";
