import { vi } from "vitest";

/** jsdom has no `matchMedia`: every query answers `matches`, until the test ends. */
export function stubMatchMedia(matches: boolean): void {
  vi.stubGlobal(
    "matchMedia",
    (media: string): MediaQueryList => ({
      addEventListener: () => undefined,
      addListener: () => undefined,
      dispatchEvent: () => false,
      matches,
      media,
      onchange: null,
      removeEventListener: () => undefined,
      removeListener: () => undefined,
    }),
  );
}
