import type { Snapshot } from "../client/types.gen";
import { zSnapshot } from "../client/zod.gen";

/**
 * A snapshot as the generated client hands it to the page: `raw` run through the contract's own validator, so a
 * fixture overlordd would never send fails here, not in a page. The validator's inferred type spells an optional member
 * `T | undefined`, which `Snapshot` (under `exactOptionalPropertyTypes`) does not; the value is the same.
 */
export function snapshotOf(raw: unknown): Snapshot {
  return zSnapshot.parse(raw) as Snapshot;
}
