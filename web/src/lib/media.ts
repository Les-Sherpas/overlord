import { useCallback, useSyncExternalStore } from "react";

/** Whether `query` matches now, re-rendering its reader when that changes (a keyboard attached to a tablet). */
export function useMediaQuery(query: string): boolean {
  const subscribe = useCallback(
    (onChange: () => void) => {
      const list = globalThis.matchMedia?.(query);
      list?.addEventListener("change", onChange);
      return () => list?.removeEventListener("change", onChange);
    },
    [query],
  );
  return useSyncExternalStore(
    subscribe,
    () => globalThis.matchMedia?.(query)?.matches ?? false,
    () => false,
  );
}
