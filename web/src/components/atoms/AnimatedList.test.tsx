import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AnimatedItem, AnimatedList, type ListMotion, useListMotion } from "./AnimatedList";

type Handle = { motion: ListMotion | null };

function Rows({
  handle,
  keys,
  marked = true,
}: {
  readonly handle: Handle;
  readonly keys: readonly string[];
  readonly marked?: boolean;
}) {
  const motion = useListMotion();
  handle.motion = motion;
  return (
    <AnimatedList aria-label="Rows" as="ul" {...(marked ? { motion } : {})}>
      {keys.map((key) => (
        <AnimatedItem as="li" itemKey={key} key={key}>
          <span>{key}</span>
          <button type="button">Done {key}</button>
          <button type="button">Edit {key}</button>
        </AnimatedItem>
      ))}
    </AnimatedList>
  );
}

/** A Web Animations stub whose animations end when the test says: `finish()` ends every one still running. */
function stubAnimate() {
  const running: { resolve: () => void; keyframes: Keyframe[]; el: Element }[] = [];
  const animate = vi.fn(function (
    this: Element,
    keyframes: Keyframe[],
    _options?: KeyframeAnimationOptions,
  ) {
    let end: () => void = () => undefined;
    const finished = new Promise<undefined>((resolve) => {
      end = () => resolve(undefined);
    });
    running.push({ el: this, keyframes, resolve: end });
    return { cancel: vi.fn(), finished };
  });
  Object.defineProperty(HTMLElement.prototype, "animate", { configurable: true, value: animate });
  return {
    animate,
    finish: async () => {
      await act(async () => {
        for (const a of running.splice(0)) {
          a.resolve();
        }
      });
    },
  };
}

afterEach(() => {
  Reflect.deleteProperty(HTMLElement.prototype, "animate");
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("an animated list", () => {
  it("draws every row and drops one at once when no animation is available", () => {
    const handle: Handle = { motion: null };
    const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
    rerender(<Rows handle={handle} keys={["a", "c"]} />);
    expect(screen.queryByText("b")).toBeNull();
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
  });

  it("fades a marked row out while it shrinks to nothing, both within 150ms, then drops it", async () => {
    const { animate, finish } = stubAnimate();
    const handle: Handle = { motion: null };
    const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
    act(() => handle.motion?.leave("b"));
    rerender(<Rows handle={handle} keys={["a", "c"]} />);
    const row = screen.getByText("b").closest("li");
    expect(row?.inert).toBe(true);
    // The fade and the shrink start together, so the rows below flow up with the fade, never after it.
    expect(animate).toHaveBeenCalledWith(
      [{ opacity: 1 }, { opacity: 0 }],
      expect.objectContaining({ duration: 100 }),
    );
    expect(animate).toHaveBeenCalledWith(
      expect.arrayContaining([expect.objectContaining({ height: "0px" })]),
      expect.objectContaining({ duration: 150 }),
    );
    await finish();
    expect(screen.queryByText("b")).toBeNull();
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
  });

  it("drops an unmarked row at once, with no fade, when the list names the rows that move", () => {
    const { animate } = stubAnimate();
    const handle: Handle = { motion: null };
    const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
    rerender(<Rows handle={handle} keys={["a", "c"]} />);
    expect(screen.queryByText("b")).toBeNull();
    expect(animate).not.toHaveBeenCalled();
  });

  it("fades every row out when the list names none", async () => {
    const { animate, finish } = stubAnimate();
    const handle: Handle = { motion: null };
    const { rerender } = render(<Rows handle={handle} keys={["a", "b"]} marked={false} />);
    rerender(<Rows handle={handle} keys={["a"]} marked={false} />);
    expect(animate).toHaveBeenCalledTimes(2);
    await finish();
    expect(screen.queryByText("b")).toBeNull();
  });

  it("brings a restored row back with a fade and a tint, and leaves the others alone", () => {
    const { animate } = stubAnimate();
    const handle: Handle = { motion: null };
    const { rerender } = render(<Rows handle={handle} keys={["a", "c"]} />);
    act(() => handle.motion?.restore("b"));
    rerender(<Rows handle={handle} keys={["a", "b", "c"]} />);
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
    const backgrounds = animate.mock.calls.filter(([frames]) =>
      frames.some((f: Keyframe) => f.backgroundColor !== undefined),
    );
    expect(backgrounds).toHaveLength(1);
    // The gap opens (a shrunk box growing back), the row fades in and holds the tint: three animations, all on it.
    const own = animate.mock.contexts.filter((el) => (el as Element).textContent?.startsWith("b"));
    expect(own).toHaveLength(3);
  });

  it("opens a row that joins a live list and fades it in, untinted, but not the rows of its first draw", () => {
    const { animate } = stubAnimate();
    const list = (keys: readonly string[]) => (
      <AnimatedList aria-label="Rows" arrivals={true} as="ul">
        {keys.map((key) => (
          <AnimatedItem as="li" itemKey={key} key={key}>
            {key}
          </AnimatedItem>
        ))}
      </AnimatedList>
    );
    const { rerender } = render(list(["a", "c"]));
    expect(animate).not.toHaveBeenCalled();
    rerender(list(["a", "b", "c"]));
    expect(animate.mock.contexts.every((el) => (el as Element).textContent === "b")).toBe(true);
    const frames = animate.mock.calls.map(([f]) => f);
    expect(frames).toContainEqual([{ opacity: 0 }, { opacity: 1 }]);
    expect(frames.some((f) => f.some((k: Keyframe) => k.backgroundColor !== undefined))).toBe(
      false,
    );
  });

  it("holds no gap once a row's exit animations end, even with the pointer still over the list", async () => {
    const { animate, finish } = stubAnimate();
    const handle: Handle = { motion: null };
    const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
    const list = screen.getByRole("list", { name: "Rows" });
    const matches = list.matches.bind(list);
    vi.spyOn(list, "matches").mockImplementation((selector) =>
      selector === ":hover" ? true : matches(selector),
    );
    act(() => handle.motion?.leave("b"));
    rerender(<Rows handle={handle} keys={["a", "c"]} />);
    const durations = animate.mock.calls.map(([, options]) => Number(options?.duration));
    expect(Math.max(...durations)).toBeLessThanOrEqual(150);
    await finish();
    expect(screen.queryByText("b")).toBeNull();
    expect(screen.getAllByRole("listitem", { hidden: true })).toHaveLength(2);
  });

  it("ignores pointer clicks on the list just after a row starts leaving, and takes them again once the guard ends", async () => {
    vi.useFakeTimers();
    try {
      const { finish } = stubAnimate();
      const handle: Handle = { motion: null };
      const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
      act(() => handle.motion?.leave("b"));
      rerender(<Rows handle={handle} keys={["a", "c"]} />);
      await finish();
      const next = screen.getByRole("button", { name: "Done c" });
      const clicked = vi.fn();
      next.addEventListener("click", clicked);
      // The second half of a double click on b's check, landing on c's.
      fireEvent.click(next, { detail: 2 });
      expect(clicked).not.toHaveBeenCalled();
      // A keyboard press is never a stray click.
      fireEvent.click(next, { detail: 0 });
      expect(clicked).toHaveBeenCalledTimes(1);
      act(() => vi.advanceTimersByTime(500));
      fireEvent.click(next, { detail: 1 });
      expect(clicked).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps a row that comes back before its fade ended, usable again", async () => {
    const { finish } = stubAnimate();
    const handle: Handle = { motion: null };
    const { rerender } = render(<Rows handle={handle} keys={["a", "b"]} />);
    act(() => handle.motion?.leave("b"));
    rerender(<Rows handle={handle} keys={["a"]} />);
    rerender(<Rows handle={handle} keys={["a", "b"]} />);
    await finish();
    const row = screen.getByText("b").closest("li");
    expect(row?.inert).toBe(false);
    expect(row?.hasAttribute("data-exiting")).toBe(false);
  });

  describe("keyboard focus after a row is removed", () => {
    it("lands on the same control in the row that takes its place", async () => {
      const { finish } = stubAnimate();
      const user = userEvent.setup();
      const handle: Handle = { motion: null };
      const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
      screen.getByRole("button", { name: "Edit b" }).focus();
      act(() => handle.motion?.leave("b"));
      rerender(<Rows handle={handle} keys={["a", "c"]} />);
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Edit c" }));
      await finish();
      await finish();
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Edit c" }));
      await user.tab({ shift: true });
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Done c" }));
    });

    it("falls back to the row before when the last row goes", async () => {
      const { finish } = stubAnimate();
      const handle: Handle = { motion: null };
      const { rerender } = render(<Rows handle={handle} keys={["a", "b"]} />);
      screen.getByRole("button", { name: "Done b" }).focus();
      act(() => handle.motion?.leave("b"));
      rerender(<Rows handle={handle} keys={["a"]} />);
      await finish();
      await finish();
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Done a" }));
    });

    it("moves focus the same way when no animation runs", () => {
      const handle: Handle = { motion: null };
      const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
      screen.getByRole("button", { name: "Done a" }).focus();
      rerender(<Rows handle={handle} keys={["b", "c"]} />);
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Done b" }));
    });

    it("leaves focus alone when it was not in the row that went", () => {
      const handle: Handle = { motion: null };
      const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
      screen.getByRole("button", { name: "Done c" }).focus();
      rerender(<Rows handle={handle} keys={["a", "c"]} />);
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Done c" }));
    });

    it("leaves focus in an open dialog the row opened, and hands it on once the dialog let it go", async () => {
      const { finish } = stubAnimate();
      const handle: Handle = { motion: null };
      const dialog = document.createElement("div");
      dialog.setAttribute("role", "dialog");
      dialog.setAttribute("data-slot", "dialog-content");
      const field = document.createElement("input");
      dialog.append(field);
      document.body.append(dialog);
      const { rerender } = render(<Rows handle={handle} keys={["a", "b", "c"]} />);
      screen.getByRole("button", { name: "Done b" }).focus();
      field.focus();
      act(() => handle.motion?.leave("b"));
      rerender(<Rows handle={handle} keys={["a", "c"]} />);
      expect(document.activeElement).toBe(field);
      dialog.remove();
      await finish();
      await finish();
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Done c" }));
    });
  });
});
