import { type Ref, type RefCallback, useCallback } from "react";

/**
 * A callback ref that focuses its element as it mounts and forwards it to `ref`, an object or a callback ref. A
 * callback ref's cleanup is returned, so React runs it on detach instead of calling the callback again with null.
 */
export function useFocusedRef<T extends HTMLElement>(ref: Ref<T>): RefCallback<T> {
  return useCallback(
    (el: T | null) => {
      el?.focus();
      if (typeof ref === "function") {
        return ref(el);
      }
      if (ref !== null) {
        ref.current = el;
      }
      return undefined;
    },
    [ref],
  );
}
