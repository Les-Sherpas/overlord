import { parseStoredList, parseStoredSizes } from "@overlord/core/storedValues";
import type { StringStore } from "@overlord/core/stringStore";
import { useCallback, useState } from "react";

/**
 * The browser's localStorage, read and written without throwing: private mode or a full store refuses, and a choice
 * then holds for this visit only.
 */
export function readStored(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** Store `value` under `key`, or drop the key for null; false when the store refused. */
export function writeStored(key: string, value: string | null): boolean {
  try {
    if (value === null) {
      window.localStorage.removeItem(key);
    } else {
      window.localStorage.setItem(key, value);
    }
    return true;
  } catch {
    return false;
  }
}

/** The browser's localStorage as a `StringStore`: what every remembered choice in the app is kept in. */
export const browserStore: StringStore = {
  read: readStored,
  write: writeStored,
};

/** A list of strings remembered per browser under `key`, `initial` until one is stored. */
export function useStoredList(
  key: string,
  initial: readonly string[],
): readonly [readonly string[], (next: readonly string[]) => void] {
  const [list, setList] = useState<readonly string[]>(
    () => parseStoredList(readStored(key)) ?? initial,
  );
  const set = (next: readonly string[]) => {
    setList(next);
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
  const [sizes, setSizes] = useState<Readonly<Record<string, number>>>(() =>
    parseStoredSizes(readStored(key)),
  );
  const set = (next: Readonly<Record<string, number>>, persist = true) => {
    setSizes(next);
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
  const [on, setOn] = useState(() => {
    const stored = key === null ? null : readStored(key);
    return stored === null ? initial : stored === "1";
  });
  const set = useCallback(
    (next: boolean) => {
      setOn(next);
      if (key !== null) {
        writeStored(key, next ? "1" : "0");
      }
    },
    [key],
  );
  return [on, set];
}
