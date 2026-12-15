import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { useWidth } from "./useWidth";

function box(width: number): HTMLElement {
  const el = document.createElement("div");
  el.getBoundingClientRect = () => ({ width }) as DOMRect;
  return el;
}

describe("useWidth", () => {
  it("measures the element it is given, and reads nothing without one", () => {
    const wide = box(300);
    const narrow = box(120);
    const drawn: (number | null)[] = [];
    const { rerender, result } = renderHook(
      ({ el }: { el: HTMLElement | null }) => {
        const width = useWidth(el);
        drawn.push(width);
        return width;
      },
      { initialProps: { el: wide as HTMLElement | null } },
    );
    expect(result.current).toBe(300);
    drawn.length = 0;
    rerender({ el: null });
    expect(drawn).toEqual([null]);
    rerender({ el: narrow });
    expect(result.current).toBe(120);
    expect(drawn).not.toContain(300);
  });
});
