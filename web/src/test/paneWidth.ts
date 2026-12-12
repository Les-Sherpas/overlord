import { vi } from "vitest";

/** jsdom lays nothing out: every element measures `width` wide until the mock is restored. */
export function stubPaneWidth(width: number): void {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue({
    bottom: 0,
    height: 0,
    left: 0,
    right: width,
    toJSON: () => ({}),
    top: 0,
    width,
    x: 0,
    y: 0,
  });
}
