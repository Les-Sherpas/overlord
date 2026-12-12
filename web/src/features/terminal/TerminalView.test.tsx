import { resizeFrame } from "@overlord/core/terminal/socket";
import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TerminalView } from "./TerminalView";

type Listener<T> = (value: T) => void;

const { CELL, FakeFitAddon, FakeTerminal } = vi.hoisted(() => {
  /** A cell of the fake screen, in pixels: what xterm measures for its font. */
  const CELL = { height: 17, width: 8 };

  /** xterm as far as `TerminalView` drives it: a grid sized by `resize`, which tells `onResize` like xterm does. */
  class FakeTerminal {
    cols = 80;
    rows = 24;
    options: Record<string, unknown> = {};
    element: HTMLElement | null = null;
    private readonly resized: Listener<{ cols: number; rows: number }>[] = [];
    open(el: HTMLElement) {
      this.element = el;
    }
    loadAddon(addon: { activate: (term: FakeTerminal) => void }) {
      addon.activate(this);
    }
    resize(cols: number, rows: number) {
      if (cols === this.cols && rows === this.rows) {
        return;
      }
      this.cols = cols;
      this.rows = rows;
      for (const listener of this.resized) {
        listener({ cols, rows });
      }
    }
    onResize(listener: Listener<{ cols: number; rows: number }>) {
      this.resized.push(listener);
      return { dispose: () => undefined };
    }
    onData() {
      return { dispose: () => undefined };
    }
    onBinary() {
      return { dispose: () => undefined };
    }
    reset() {}
    write() {}
    dispose() {}
  }

  /** FitAddon's contract: the grid that fills the box xterm opened into, whole cells only. */
  class FakeFitAddon {
    private term: FakeTerminal | null = null;
    activate(term: FakeTerminal) {
      this.term = term;
    }
    fit() {
      const el = this.term?.element;
      if (el) {
        this.term?.resize(
          Math.floor(el.clientWidth / CELL.width),
          Math.floor(el.clientHeight / CELL.height),
        );
      }
    }
  }

  return { CELL, FakeFitAddon, FakeTerminal };
});

vi.mock("@xterm/xterm", () => ({ Terminal: FakeTerminal }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: FakeFitAddon }));

class FakeSocket {
  static readonly OPEN = 1;
  static last: FakeSocket | null = null;
  readyState = 0;
  binaryType = "blob";
  readonly sent: unknown[] = [];
  onopen: (() => void) | null = null;
  onmessage: (() => void) | null = null;
  onclose: (() => void) | null = null;
  constructor() {
    FakeSocket.last = this;
  }
  send(data: unknown) {
    this.sent.push(data);
  }
  close() {}
}

let boxResized: () => void = () => undefined;
let box = { height: 0, width: 0 };

beforeEach(() => {
  box = { height: 0, width: 0 };
  vi.stubGlobal("WebSocket", FakeSocket);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(changed: () => void) {
        boxResized = changed;
      }
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(() => box.height);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(() => box.width);
});

afterEach(() => {
  FakeSocket.last = null;
});

function openShell() {
  render(<TerminalView id="t1" />);
  const socket = FakeSocket.last;
  if (socket === null) {
    throw new Error("TerminalView opened no socket");
  }
  act(() => {
    socket.readyState = FakeSocket.OPEN;
    socket.onopen?.();
  });
  return socket;
}

describe("TerminalView's window follows the height it is given", () => {
  it("refits the rows when the box shrinks, as when the status strip below grows, and tells the shell", () => {
    box = { height: 30 * CELL.height, width: 100 * CELL.width };
    const socket = openShell();
    expect(socket.sent.at(-1)).toBe(resizeFrame(100, 30));

    box = { height: 28 * CELL.height + 5, width: 100 * CELL.width };
    act(() => boxResized());

    expect(socket.sent.at(-1)).toBe(resizeFrame(100, 28));
  });

  it("keeps the window as it was while its tab is hidden and the box measures zero", () => {
    box = { height: 30 * CELL.height, width: 100 * CELL.width };
    const socket = openShell();
    const before = socket.sent.length;

    box = { height: 0, width: 0 };
    act(() => boxResized());

    expect(socket.sent).toHaveLength(before);
  });
});
