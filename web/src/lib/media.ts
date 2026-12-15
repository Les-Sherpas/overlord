import { useCallback, useSyncExternalStore } from "react";

/**
 * Whether `query` matches now, re-rendering its reader when that changes (a keyboard attached to a tablet).
 * `fallback` answers where the browser has no `matchMedia`.
 */
export function useMediaQuery(query: string, fallback: () => boolean = () => false): boolean {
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
    () => globalThis.matchMedia?.(query)?.matches ?? fallback(),
    () => false,
  );
}
