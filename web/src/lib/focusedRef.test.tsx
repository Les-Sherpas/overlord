import { render } from "@testing-library/react";
import { createRef, type Ref } from "react";
import { describe, expect, it, vi } from "vitest";
import { useFocusedRef } from "./focusedRef";

function Panel({ panel }: { readonly panel: Ref<HTMLElement> }) {
  return <section ref={useFocusedRef(panel)} tabIndex={-1} />;
}

describe("useFocusedRef", () => {
  it("focuses the element and fills an object ref, then clears it on unmount", () => {
    const panel = createRef<HTMLElement>();
    const { unmount } = render(<Panel panel={panel} />);
    expect(panel.current).not.toBeNull();
    expect(document.activeElement).toBe(panel.current);
    unmount();
    expect(panel.current).toBeNull();
  });

  it("runs a callback ref's cleanup on unmount instead of calling it with null", () => {
    const cleanup = vi.fn();
    const seen: (HTMLElement | null)[] = [];
    const { unmount } = render(
      <Panel
        panel={(el) => {
          seen.push(el);
          return cleanup;
        }}
      />,
    );
    expect(seen).toHaveLength(1);
    expect(seen[0]).toBe(document.activeElement);
    unmount();
    expect(cleanup).toHaveBeenCalledOnce();
    expect(seen).toHaveLength(1);
  });
});
