import { parseStoredList, parseStoredSizes } from "@overlord/core/storedValues";
import type { StringStore } from "@overlord/core/stringStore";
import { useCallback, useState } from "react";

/**
 * A web `Storage` as a `StringStore`, read and written without throwing: private mode or a full store refuses, a read
 * then answers null and a write false. `storage` is called on each access, since touching `window.localStorage` itself
 * can throw.
 */
function webStore(storage: () => Storage): StringStore {
  return {
    read: (key) => {
      try {
        return storage().getItem(key);
      } catch {
        return null;
      }
    },
    write: (key, value) => {
      try {
        if (value === null) {
          storage().removeItem(key);
        } else {
          storage().setItem(key, value);
        }
        return true;
      } catch {
        return false;
      }
    },
  };
}

/** The browser's localStorage as a `StringStore`: what every remembered choice in the app is kept in. */
export const browserStore: StringStore = webStore(() => window.localStorage);

/** This tab's session storage as a `StringStore`: a reload keeps it, closing the tab forgets it. */
export const tabStore: StringStore = webStore(() => window.sessionStorage);

/**
 * The browser's localStorage, read without throwing: private mode or a full store refuses, and a choice then holds for
 * this visit only.
 */
export function readStored(key: string): string | null {
  return browserStore.read(key);
}

/** Store `value` under `key`, or drop the key for null; false when the store refused. */
export function writeStored(key: string, value: string | null): boolean {
  return browserStore.write(key, value);
}

/**
 * A value read from `key` once, then held in this component's state; a new `key` reads its own stored value in the same
 * render, so the caller never sees the previous key's value under the new one. `hold` is the state's own setter: it
 * keeps its identity, and is given the key the value belongs to.
 */
function useHeldPerKey<T>(
  key: string | null,
  read: () => T,
): readonly [T, (held: { readonly key: string | null; readonly value: T }) => void] {
  const [held, hold] = useState(() => ({ key, value: read() }));
  if (held.key !== key) {
    const value = read();
    hold({ key, value });
    return [value, hold];
  }
  return [held.value, hold];
}

/** A list of strings remembered per browser under `key`, `initial` until one is stored. */
export function useStoredList(
  key: string,
  initial: readonly string[],
): readonly [readonly string[], (next: readonly string[]) => void] {
  const [list, hold] = useHeldPerKey<readonly string[]>(
    key,
    () => parseStoredList(readStored(key)) ?? initial,
  );
  const set = (next: readonly string[]) => {
    hold({ key, value: next });
    writeStored(key, JSON.stringify(next));
  };
  return [list, set];
}

/**
 * Numbers by name remembered per browser under `key`; an empty record drops the key. `persist: false` changes them for
 * this page only (a drag in progress), until a later set keeps them.
 */
export function useStoredSizes(
  key: string,
): readonly [
  Readonly<Record<string, number>>,
  (next: Readonly<Record<string, number>>, persist?: boolean) => void,
] {
  const [sizes, hold] = useHeldPerKey<Readonly<Record<string, number>>>(key, () =>
    parseStoredSizes(readStored(key)),
  );
  const set = (next: Readonly<Record<string, number>>, persist = true) => {
    hold({ key, value: next });
    if (persist) {
      writeStored(key, Object.keys(next).length === 0 ? null : JSON.stringify(next));
    }
  };
  return [sizes, set];
}

/**
 * An on/off choice remembered per browser under `key` as "1" or "0" (a null key keeps it for this visit only). The
 * setter keeps its identity while `key` does, so a memoised child it reaches does not redraw for it.
 */
export function usePersistedFlag(
  key: string | null,
  initial = false,
): readonly [boolean, (on: boolean) => void] {
  const [on, hold] = useHeldPerKey(key, () => {
    const stored = key === null ? null : readStored(key);
    return stored === null ? initial : stored === "1";
  });
  const set = useCallback(
    (next: boolean) => {
      hold({ key, value: next });
      if (key !== null) {
        writeStored(key, next ? "1" : "0");
      }
    },
    [hold, key],
  );
  return [on, set];
}
