import { render } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useLogScrollbar } from "./useLogScrollbar";

/** A log whose box is `offset` wide and whose content box is `client` wide: the difference is its scrollbar. */
function sized(el: HTMLElement, offset: number, client: number) {
  Object.defineProperty(el, "offsetWidth", { configurable: true, value: offset });
  Object.defineProperty(el, "clientWidth", { configurable: true, value: client });
}

function Page() {
  const log = useRef<HTMLDivElement>(null);
  useLogScrollbar(log);
  return (
    <div className="reading" data-testid="root">
      <div data-testid="log" ref={log} role="log" />
    </div>
  );
}

let resized: () => void = () => {};

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("useLogScrollbar", () => {
  it("publishes the log's scrollbar width on the reading root, follows it as it changes, and withdraws it", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(callback: () => void) {
          resized = callback;
        }
        observe() {}
        disconnect() {}
      },
    );
    const page = render(<Page />);
    const root = page.getByTestId("root");
    expect(root.style.getPropertyValue("--log-scrollbar")).toBe("0px");

    sized(page.getByTestId("log"), 900, 889);
    resized();
    expect(root.style.getPropertyValue("--log-scrollbar")).toBe("11px");

    page.unmount();
    expect(root.style.getPropertyValue("--log-scrollbar")).toBe("");
  });
});
