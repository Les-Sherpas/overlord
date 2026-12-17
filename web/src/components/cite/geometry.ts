/**
 * Where a Cite button stands over a frame of text: the chat's log (`CiteSelection`) and an artifact's view
 * (`ArtifactCite`) place it alike.
 */

/** Room under a selection for the Cite button, in px: less, and it stands over the selection. */
export const BUTTON_ROOM = 44;

/** The least space kept between a button and either side edge of the frame, in px. */
export const FRAME_MARGIN = 8;

/** `centre` kept far enough from the frame's edges that a box `size` wide, centred on it, stays inside. */
export function clamp(centre: number, size: number, width: number): number {
  const half = Math.min(size, width - 2 * FRAME_MARGIN) / 2 + FRAME_MARGIN;
  return Math.min(Math.max(centre, half), width - half);
}

/**
 * The frame's own box, clipping what it holds and letting every pointer through: the Cite button
 * follows the text as it scrolls, and never draws past the frame over the header, the composer or the bar around it. Over
 * the navigator (`z-pane-popover` against its `z-float`) and under every overlay (`z-overlay`).
 */
export const CLIP = "pointer-events-none absolute inset-0 z-pane-popover overflow-hidden";
