import type { PinView } from "@overlord/api/client/types.gen";
import { useState } from "react";
import { kindOf } from "./lists";

/** What the list shows: every pin, or one kind. */
export type ShownKind = "all" | PinView["kind"];

/**
 * The Notes page's kind filter: while both kinds are pinned, the list can be narrowed to one; it falls back to every pin
 * once its kind runs out. `count` is each kind's number of pins, an artifact's pin counting with the documents.
 */
export function usePinFilter(pins: readonly PinView[]): {
  readonly both: boolean;
  readonly count: Readonly<Record<PinView["kind"], number>>;
  readonly shown: ShownKind;
  readonly rows: readonly PinView[];
  readonly pick: (next: ShownKind) => void;
} {
  const [picked, setPicked] = useState<ShownKind>("all");
  const count = { doc: 0, note: 0 };
  for (const pin of pins) {
    count[kindOf(pin)] += 1;
  }
  const both = count.doc > 0 && count.note > 0;
  if (!both && picked !== "all") {
    // Once one kind runs out the pick is moot: a kind pinned later must not meet a stale narrowing.
    setPicked("all");
  }
  const shown: ShownKind = both ? picked : "all";
  const rows = shown === "all" ? pins : pins.filter((p) => kindOf(p) === shown);
  return { both, count, pick: setPicked, rows, shown };
}
