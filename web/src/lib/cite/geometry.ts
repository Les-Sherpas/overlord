/**
 * Where the Cite row (`CiteActions`) stands over a frame of text: the chat's log (`CiteSelection`) and an artifact's
 * view (`ArtifactPanel`) place it alike.
 */

import type { Pick } from "@overlord/core/artifacts/useCiting";
import type { CSSProperties } from "react";

/** Room under a selection for the Cite button, in px: less, and it stands over the selection. */
export const BUTTON_ROOM = 44;

/** Between the Cite row and the part it is about, and between the row and the frame's edge, in px. */
export const CITE_GAP = 6;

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

/**
 * Where a row `room` px tall stands for a part spanning `top` to `bottom` in a frame `height` tall: under the visible
 * part of it when that fits, else above it, else inside the frame at its bottom edge, so a part taller than the frame or
 * clipped by its edge never takes the row out of the frame with it.
 */
export function stand(top: number, bottom: number, height: number, room: number): CSSProperties {
  if (height <= 0) {
    return { top: bottom + CITE_GAP };
  }
  const from = Math.max(top, 0);
  const to = Math.min(bottom, height);
  if (height - to >= room) {
    return { top: to + CITE_GAP };
  }
  if (from >= room) {
    return { bottom: height - from + CITE_GAP };
  }
  return {
    bottom: Math.min(
      Math.max(height - to + CITE_GAP, CITE_GAP),
      Math.max(height - room - CITE_GAP, CITE_GAP),
    ),
  };
}

/**
 * Where the Cite row stands over an artifact's pick, following the part as the page scrolls since the pick (`at` then,
 * `now` now): its place, and `away` while the part is out of the frame's view. `size` is the row's width to keep inside
 * the frame.
 */
export function placeOfPick(
  pick: Pick,
  size: number,
): { readonly place: CSSProperties; readonly away: boolean } {
  const { frame, picked } = pick;
  const width = frame.width > 0 ? frame.width : size + 2 * FRAME_MARGIN;
  const top = picked.rect.y + pick.at.y - pick.now.y;
  const bottom = top + picked.rect.height;
  const centre = picked.rect.x + picked.rect.width / 2 + pick.at.x - pick.now.x;
  return {
    away: frame.height > 0 && (bottom < 0 || top > frame.height),
    place: { left: clamp(centre, size, width), ...stand(top, bottom, frame.height, BUTTON_ROOM) },
  };
}
