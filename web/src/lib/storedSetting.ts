import { createListeners } from "@/lib/listeners";
import { readStored, writeStored } from "@/lib/storage";

/**
 * A setting kept in this browser's storage under `keys`, as a module-level store for `useSyncExternalStore`: `now`
 * parses the stored strings again only when one of them changed, so it hands back one snapshot per stored value;
 * `write` stores one key and tells the listeners, unless the store refused it (private mode, full); a setting written
 * under several keys writes them with `writeStored` and calls `notify` once. `followOtherTabs` also tells them when
 * another tab changes one of the keys. `drawOnce` is the start of a setting drawn on the page: it calls `draw` now, on
 * each change and on another tab's change, once per store; it returns false, doing nothing, when the store already draws.
 */
export function storedSetting<T>(
  keys: readonly string[],
  parse: (raws: readonly (string | null)[]) => T,
): {
  readonly now: () => T;
  readonly subscribe: (listener: () => void) => () => void;
  readonly notify: () => void;
  readonly write: (key: string, value: string | null) => boolean;
  readonly followOtherTabs: () => void;
  readonly drawOnce: (draw: () => void) => boolean;
} {
  const { notify, subscribe } = createListeners();
  let cached: { readonly raws: readonly (string | null)[]; readonly value: T } | null = null;
  let drawing = false;
  const followOtherTabs = () =>
    window.addEventListener("storage", (event) => {
      if (event.key === null || keys.includes(event.key)) {
        notify();
      }
    });
  return {
    drawOnce: (draw) => {
      if (drawing) {
        return false;
      }
      drawing = true;
      draw();
      subscribe(draw);
      followOtherTabs();
      return true;
    },
    followOtherTabs,
    notify,
    now: () => {
      const raws = keys.map(readStored);
      if (cached === null || raws.some((raw, i) => raw !== cached?.raws[i])) {
        cached = { raws, value: parse(raws) };
      }
      return cached.value;
    },
    subscribe,
    write: (key, value) => {
      if (!writeStored(key, value)) {
        return false;
      }
      notify();
      return true;
    },
  };
}
