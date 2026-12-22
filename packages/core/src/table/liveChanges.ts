import { useEffect, useMemo, useState } from "react";

/** More rows than this changing in one update is a bulk change (a reconnect, a restore): it reads as a refresh, never a flash per row. */
export const BULK_CAP = 20;

/** How long a changed row stays marked: the tint holds this long, then fades. */
export const HOLD_MS = 1400;

type Mark<V> = { readonly before: V; readonly expires: number };

type Seen<V> = {
  readonly values: ReadonlyMap<string, V>;
  readonly marks: ReadonlyMap<string, Mark<V>>;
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
  const values = valuesOf(rows, key, pick);
  const [seen, setSeen] = useState<Seen<V>>(() => ({ marks: NONE, values }));
  let moved: [string, V][] | undefined;
  let reshaped = values.size !== seen.values.size;
  for (const [id, value] of values) {
    const before = seen.values.get(id);
    if (before === undefined) {
      reshaped ||= !seen.values.has(id);
    } else if (!same(before, value)) {
      moved ??= [];
      moved.push([id, before]);
    }
  }

  let marks = seen.marks;
  if (moved !== undefined || reshaped) {
    if (moved !== undefined && moved.length <= BULK_CAP) {
      const expires = performance.now() + HOLD_MS;
      const next = new Map(marks);
      for (const [id, before] of moved) {
        next.set(id, { before, expires });
      }
      marks = next;
    }
    setSeen({ marks, values });
  }

  useEffect(() => {
    if (marks.size === 0) {
      return;
    }
    let earliest = Infinity;
    for (const { expires } of marks.values()) {
      earliest = Math.min(earliest, expires);
    }
    const timer = setTimeout(
      () => {
        const now = performance.now();
        setSeen((s) => {
          let remaining: Map<string, Mark<V>> | undefined;
          for (const [id, mark] of s.marks) {
            if (mark.expires > now) {
              remaining ??= new Map();
              remaining.set(id, mark);
            }
          }
          return { marks: remaining ?? NONE, values: s.values };
        });
      },
      Math.ceil(earliest - performance.now()),
    );
    return () => clearTimeout(timer);
  }, [marks]);

  return useMemo(
    () => (marks.size === 0 ? NONE : new Map(Array.from(marks, ([id, mark]) => [id, mark.before]))),
    [marks],
  );
}

function valuesOf<T, V>(
  rows: readonly T[],
  key: (row: T) => string,
  pick: (row: T) => V,
): ReadonlyMap<string, V> {
  return new Map(rows.map((row) => [key(row), pick(row)]));
}
