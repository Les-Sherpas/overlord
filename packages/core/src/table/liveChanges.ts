import { useEffect, useState } from "react";

/** More rows than this changing in one update is a bulk change (a reconnect, a restore): it reads as a refresh, never a flash per row. */
export const BULK_CAP = 20;

/** How long a changed row stays marked: the tint holds this long, then fades. */
export const HOLD_MS = 1400;

type Seen<V> = {
  readonly values: ReadonlyMap<string, V>;
  readonly changes: ReadonlyMap<string, V>;
};

const NONE: ReadonlyMap<string, never> = new Map<string, never>();

/**
 * The rows whose watched value changed under a live update, each with the value it had before, for `HOLD_MS` after.
 * The first draw changes nothing, a row that appears is new rather than changed, and an update changing more than
 * `BULK_CAP` rows marks none. Computed during the render that draws the change, so a row can mount its entrance in
 * that same commit.
 */
export function useLiveChanges<T, V>(
  rows: readonly T[],
  key: (row: T) => string,
  pick: (row: T) => V,
  same: (a: V, b: V) => boolean,
): ReadonlyMap<string, V> {
  const [seen, setSeen] = useState<Seen<V>>(() => ({
    changes: NONE,
    values: valuesOf(rows, key, pick),
  }));
  const values = valuesOf(rows, key, pick);
  const moved = [...values].filter(([id, v]) => {
    const before = seen.values.get(id);
    return before !== undefined && !same(before, v);
  });
  const reshaped =
    values.size !== seen.values.size || [...values.keys()].some((id) => !seen.values.has(id));
  let changes = seen.changes;
  if (moved.length > 0 || reshaped) {
    if (moved.length > 0 && moved.length <= BULK_CAP) {
      const before = moved.map(([id]) => [id, seen.values.get(id) as V] as const);
      changes = new Map([...seen.changes, ...before]);
    }
    setSeen({ changes, values });
  }
  useEffect(() => {
    if (changes.size === 0) {
      return;
    }
    const timer = setTimeout(() => {
      setSeen((s) => (s.changes === changes ? { changes: NONE, values: s.values } : s));
    }, HOLD_MS);
    return () => clearTimeout(timer);
  }, [changes]);
  return changes;
}

function valuesOf<T, V>(
  rows: readonly T[],
  key: (row: T) => string,
  pick: (row: T) => V,
): ReadonlyMap<string, V> {
  return new Map(rows.map((row) => [key(row), pick(row)]));
}
