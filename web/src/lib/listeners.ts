/**
 * The listeners of a module-level store, as `useSyncExternalStore` takes them: `subscribe` adds one and returns its
 * removal, `notify` calls every one. Each store keeps its own value and snapshot; this is only who hears a change.
 */
export function createListeners(): {
  readonly notify: () => void;
  readonly subscribe: (listener: () => void) => () => void;
} {
  const listeners = new Set<() => void>();
  return {
    notify: () => {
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
