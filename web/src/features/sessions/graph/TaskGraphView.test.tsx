import { panelRows } from "@overlord/core/sessions/rows";
import { type TaskGraph, taskGraphOf } from "@overlord/core/sessions/taskGraph";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { graphSnapshot } from "./fixtures";
import { clearPositions, readPositions } from "./graphStore";
import { TaskGraphView } from "./TaskGraphView";

const BOX = { bottom: 700, height: 700, left: 0, right: 1100, top: 0, width: 1100, x: 0, y: 0 };

beforeEach(() => {
  // jsdom has no pointer capture.
  Object.assign(Element.prototype, { setPointerCapture: vi.fn() });
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue({
    ...BOX,
    toJSON: () => BOX,
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function graphOf(size: 10 | 30 | 60 = 30, projects = false): TaskGraph {
  const snapshot = graphSnapshot(size, { projects });
  return taskGraphOf(snapshot, panelRows(snapshot));
}

function view(overrides: Partial<Parameters<typeof TaskGraphView>[0]> = {}) {
  const props = {
    graph: graphOf(),
    group: "repo" as const,
    lit: null,
    onLit: vi.fn(),
    onPin: vi.fn(),
    phone: false,
    pinned: null,
    reduced: true,
    vocab: {},
    waits: { now: 1_800_000_020_000, titles: new Map(), vocab: {} },
    workspace: "test",
    ...overrides,
  };
  return { ...render(<TaskGraphView {...props} />), props };
}

const dot = (name: string) => screen.getByRole("button", { name });

describe("the Graph view", () => {
  it("draws every open task as a focusable dot", () => {
    view();
    expect(
      screen.getAllByRole("button", { name: /.+/u }).filter((b) => b.dataset.node),
    ).toHaveLength(30);
  });

  it("floats a card for a focused dot and clears it on Escape", () => {
    const { props } = view();
    act(() => dot("Serve migration claims on SlotRow").focus());
    const card = document.querySelector('[data-slot="graph-card"]');
    expect(card?.textContent).toContain("Serve migration claims on SlotRow");
    expect(card?.textContent).toContain("Click to pin");
    fireEvent.keyDown(screen.getByRole("button", { name: "Serve migration claims on SlotRow" }), {
      key: "Escape",
    });
    expect(document.querySelector('[data-slot="graph-card"]')).toBeNull();
    expect(props.onPin).toHaveBeenCalledWith(null);
  });

  it("names both PR owners on focus cards and shortens unlinked checkout paths", () => {
    const base = graphSnapshot(10);
    const snapshot = {
      ...base,
      table: {
        ...base.table,
        subjects: base.table.subjects.map((subject) => {
          switch (subject.slug) {
            case "slot-claims-api":
              return {
                ...subject,
                links: subject.links.map((link) => ({ ...link, pr: 42, repo: "one/service" })),
              };
            case "ticket-follows-column":
              return {
                ...subject,
                links: subject.links.map((link) => ({ ...link, pr: 42, repo: "two/service" })),
              };
            case "blocker-history":
              return { ...subject, links: [], repo: "/local/service" };
            default:
              return subject;
          }
        }),
      },
    };
    view({ graph: taskGraphOf(snapshot, panelRows(snapshot)) });

    for (const [id, label] of [
      ["slot-claims-api", "one/service"],
      ["ticket-follows-column", "two/service"],
      ["blocker-history", "service"],
    ] as const) {
      const target = screen.getAllByRole("button").find((button) => button.dataset.node === id);
      act(() => target?.focus());
      const card = document.querySelector<HTMLElement>('[data-slot="graph-card"]');
      if (card === null) {
        throw new Error(`Missing focus card for ${id}`);
      }
      expect(within(card).getByText(label)).toBeTruthy();
      if (id !== "blocker-history") {
        expect(within(card).getByText("#42")).toBeTruthy();
      } else {
        expect(within(card).queryByText("#42")).toBeNull();
      }
    }
  });

  it("names what a task waits on by task name, never by slug", () => {
    view();
    act(() => dot("Parole go-live").focus());
    const card = document.querySelector('[data-slot="graph-card"]')?.textContent ?? "";
    expect(card).not.toContain("parole-web-default-origin");
  });

  it("pins on Enter and on a click that did not drag", () => {
    const { props } = view();
    fireEvent.keyDown(dot("Serve migration claims on SlotRow"), { key: "Enter" });
    expect(props.onPin).toHaveBeenLastCalledWith("slot-claims-api");
    const target = dot("Store follows on tickets");
    fireEvent.pointerDown(target, { clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerUp(target, { clientX: 11, clientY: 10, pointerId: 1 });
    expect(props.onPin).toHaveBeenLastCalledWith("ticket-follows-column");
  });

  it("does not pin when the pointer dragged the dot", () => {
    const { props } = view();
    const target = dot("Store follows on tickets");
    fireEvent.pointerDown(target, { clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(target, { clientX: 60, clientY: 40, pointerId: 1 });
    fireEvent.pointerUp(target, { clientX: 60, clientY: 40, pointerId: 1 });
    expect(props.onPin).not.toHaveBeenCalled();
  });

  it.each(["pinch", "cancel"] as const)(
    "releases a dragged dot and lets the graph settle after a %s",
    (interrupt) => {
      vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
      const workspace = `test-drag-${interrupt}`;
      clearPositions(workspace);
      const { props } = view({ graph: graphOf(10), reduced: false, workspace });
      const target = dot("Serve migration claims on SlotRow");
      const svg = screen.getByLabelText(/^Graph of/u);
      const world = svg.firstElementChild;
      const center = () => {
        const node = target.getAttribute("transform")?.match(/^translate\((\S+) (\S+)\)$/u);
        const camera = world
          ?.getAttribute("transform")
          ?.match(/^translate\((\S+) (\S+)\) scale\((\S+)\)$/u);
        const { left, top } = svg.getBoundingClientRect();
        const scale = Number(camera?.[3]);
        return {
          x: left + Number(camera?.[1]) + Number(node?.[1]) * scale,
          y: top + Number(camera?.[2]) + Number(node?.[2]) * scale,
        };
      };
      const initial = center();
      const start = { clientX: initial.x, clientY: initial.y, pointerId: 1, pointerType: "touch" };
      const moved = { ...start, clientX: 900, clientY: 600 };
      fireEvent.pointerDown(target, start);
      fireEvent.pointerMove(target, moved);
      act(() => vi.advanceTimersByTime(16));
      const held = center();
      // The SVG rounds world coordinates to a tenth before camera projection.
      expect(held.x).toBeCloseTo(moved.clientX, 0);
      expect(held.y).toBeCloseTo(moved.clientY, 0);

      if (interrupt === "pinch") {
        const second = { ...moved, clientX: 950, pointerId: 2 };
        const camera = world?.getAttribute("transform");
        expect(readPositions(props.workspace).has("slot-claims-api")).toBe(false);
        fireEvent.pointerDown(target, second);
        // Keep both fingers down so neither pointer-up can release the dragged dot.
        act(() => vi.advanceTimersByTime(2400));
        expect(world?.getAttribute("transform")).toBe(camera);
        const duringPinch = center();
        expect(Math.hypot(duringPinch.x - held.x, duringPinch.y - held.y)).toBeGreaterThan(1);
        expect(readPositions(props.workspace).get("slot-claims-api")).toBeDefined();
        fireEvent.pointerUp(target, second);
        fireEvent.pointerUp(target, moved);
      } else {
        fireEvent.pointerCancel(target, moved);
      }
      act(() => vi.advanceTimersByTime(2400));

      const settled = center();
      expect(Math.hypot(settled.x - held.x, settled.y - held.y)).toBeGreaterThan(1);
      expect(readPositions(props.workspace).get("slot-claims-api")).toBeDefined();
      expect(props.onPin).not.toHaveBeenCalled();
    },
  );

  it("shows the pinned task's name beside an Unpin control", () => {
    const { props } = view({ pinned: "slot-claims-api" });
    fireEvent.click(screen.getByRole("button", { name: /Unpin Serve migration claims/u }));
    expect(props.onPin).toHaveBeenCalledWith(null);
  });

  it("lights only the tasks of the lit pulse class and dims the rest", () => {
    view({ lit: "down" });
    const fills = [
      ...document.querySelectorAll<SVGCircleElement>("[data-node] circle:not(.focus)"),
    ];
    const dim = fills.filter((c) => c.style.fill === "var(--muted)");
    expect(dim.length).toBeGreaterThan(20);
    const stuck = dot("Retry provider 529s with backoff").querySelector(
      "circle:not(.focus)",
    ) as SVGCircleElement;
    expect(stuck.style.fill).toBe("var(--danger-core)");
  });

  it("steps through the lit class with the arrow keys", () => {
    const { props } = view({ lit: "working" });
    const shell = document.querySelector('[data-slot="task-graph"]') as HTMLElement;
    fireEvent.keyDown(shell, { key: "ArrowRight" });
    fireEvent.keyDown(shell, { key: "Escape" });
    expect(props.onLit).toHaveBeenCalledWith(null);
  });

  it("keeps the spotlight camera and keyboard position across an equivalent graph refresh", () => {
    const { props, rerender } = view({ lit: "working" });
    const shell = screen.getByLabelText(/^Graph of/u).closest('[data-slot="task-graph"]');
    if (shell === null) {
      throw new Error("Missing graph");
    }
    const svg = screen.getByLabelText(/^Graph of/u);
    const camera = () => svg.firstElementChild?.getAttribute("transform");

    fireEvent.keyDown(shell, { key: "ArrowRight" });
    const first = camera();
    fireEvent.keyDown(shell, { key: "ArrowRight" });
    const second = camera();
    expect(second).not.toBe(first);

    const start = { clientX: 40, clientY: 100, pointerId: 1, pointerType: "mouse" };
    const finish = { ...start, clientX: 125, clientY: 145 };
    fireEvent.pointerDown(svg, start);
    fireEvent.pointerMove(svg, finish);
    fireEvent.pointerUp(svg, finish);
    const panned = camera();
    expect(panned).not.toBe(second);

    rerender(<TaskGraphView {...props} graph={graphOf()} />);
    expect(camera()).toBe(panned);
    fireEvent.keyDown(shell, { key: "ArrowLeft" });
    expect(camera()).toBe(first);
  });

  it("lists what needs a look with its reason, loudest first, and pins from the list", () => {
    const { props } = view();
    const list = screen.getByRole("region", { name: "Needs a look" });
    const rows = within(list).getAllByRole("button").slice(1);
    expect(rows[0]?.textContent).toContain("Retry provider 529s");
    fireEvent.click(rows[1] as HTMLElement);
    expect(props.onPin).toHaveBeenCalled();
  });
});

describe("motion", () => {
  it("under reduced motion runs to rest unseen: labels are placed at once and no frame is scheduled", () => {
    const raf = vi.spyOn(globalThis, "requestAnimationFrame");
    view({ reduced: true });
    expect(raf).not.toHaveBeenCalled();
    const label = [...document.querySelectorAll<SVGTextElement>("text")].find(
      (t) => t.textContent === "Retry provider 529s wit…",
    );
    expect(label?.style.opacity).toBe("1");
    expect(label?.getAttribute("x")).not.toBeNull();
  });

  it("otherwise steps the simulation frame by frame", () => {
    const raf = vi.spyOn(globalThis, "requestAnimationFrame").mockReturnValue(1);
    view({ reduced: false });
    expect(raf).toHaveBeenCalled();
  });

  it("a drag jumps under reduced motion: the dot is where it was dropped, with no frame", () => {
    const raf = vi.spyOn(globalThis, "requestAnimationFrame");
    view({ reduced: true });
    const target = dot("Store follows on tickets");
    fireEvent.pointerDown(target, { clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(target, { clientX: 300, clientY: 200, pointerId: 1 });
    expect(raf).not.toHaveBeenCalled();
  });
});

describe("on a phone", () => {
  it.each([
    { end: "pointerCancel", endY: 100, gesture: "a canceled touch" },
    { end: "pointerUp", endY: 30, gesture: "a swipe" },
  ] as const)("does not pin on $gesture but pins the next tap", ({ end, endY }) => {
    const { props } = view({ graph: graphOf(10), phone: true });
    const target = dot("Serve migration claims on SlotRow");
    const start = { clientX: 40, clientY: 100, pointerId: 1, pointerType: "touch" };
    const finish = { ...start, clientY: endY };
    fireEvent.pointerDown(target, start);
    if (endY !== start.clientY) {
      fireEvent.pointerMove(target, finish);
    }
    fireEvent[end](target, finish);
    expect(props.onPin).not.toHaveBeenCalled();

    fireEvent.pointerDown(target, start);
    fireEvent.pointerUp(target, { ...start, clientY: 101 });
    expect(props.onPin).toHaveBeenCalledExactlyOnceWith("slot-claims-api");
  });

  it("folds the needs-a-look list behind a button, and offers no zoom controls", () => {
    view({ phone: true });
    expect(
      screen.getByRole("button", { name: /Needs a look/u }).getAttribute("aria-expanded"),
    ).toBe("false");
    expect(screen.queryByRole("button", { name: "Zoom in" })).toBeNull();
  });
});
