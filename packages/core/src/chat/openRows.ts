import { createContext, useCallback, useContext, useState, useSyncExternalStore } from "react";

/**
 * Which of the transcript's rows the user opened or closed themself, by row key, at every depth; a row they never touched
 * follows `details`, the chat header's Details switch.
 */
export type OpenRows = {
  readonly details: boolean;
  readonly get: (key: string) => boolean | undefined;
  readonly set: (key: string, open: boolean) => void;
  readonly subscribe: (listener: () => void) => () => void;
};

export function openRows(details: boolean): OpenRows {
  const chosen = new Map<string, boolean>();
  const listeners = new Set<() => void>();
  return {
    details,
    get: (key) => chosen.get(key),
    set: (key, open) => {
      chosen.set(key, open);
      for (const listener of listeners) {
        listener();
      }
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export const OpenRowsContext = createContext<OpenRows | null>(null);

const NO_STORE = () => () => undefined;

/**
 * Whether the row `key` is open, and the way to open or close it: the user's choice, else open when `defaultOpen` or the
 * Details switch says so. Outside a transcript (a story, a test) the row keeps its own state.
 */
export function useRowOpen(
  key: string,
  defaultOpen = false,
): readonly [boolean, (open: boolean) => void] {
  const rows = useContext(OpenRowsContext);
  const [local, setLocal] = useState<boolean | undefined>(undefined);
  const chosen = useSyncExternalStore(rows?.subscribe ?? NO_STORE, () => rows?.get(key));
  const set = useCallback(
    (open: boolean) => (rows === null ? setLocal(open) : rows.set(key, open)),
    [rows, key],
  );
  const open = (rows === null ? local : chosen) ?? (defaultOpen || (rows?.details ?? false));
  return [open, set];
}
