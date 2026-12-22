// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BULK_CAP, HOLD_MS, useLiveChanges } from "./liveChanges";

type Row = { readonly id: string; readonly state: string };

const rowsOf = (n: number, state: string): Row[] =>
  Array.from({ length: n }, (_, i) => ({ id: `r${i}`, state }));

function watch(initial: readonly Row[]) {
  return renderHook(
    ({ rows }: { rows: readonly Row[] }) =>
      useLiveChanges(
        rows,
        (r) => r.id,
        (r) => r.state,
        (a, b) => a === b,
      ),
    { initialProps: { rows: initial } },
  );
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("useLiveChanges", () => {
  it("marks nothing on the first draw, nor when the rows arrive after an empty one", () => {
    const view = watch([]);
    expect(view.result.current.size).toBe(0);
    view.rerender({ rows: rowsOf(3, "testing") });
    expect(view.result.current.size).toBe(0);
  });

  it("marks a row whose value changed, with the value it had, and not one that is new", () => {
    const view = watch(rowsOf(2, "testing"));
    view.rerender({
      rows: [
        { id: "r0", state: "merged" },
        { id: "r1", state: "testing" },
        { id: "r2", state: "new" },
      ],
    });
    expect([...view.result.current]).toEqual([["r0", "testing"]]);
  });

  it("holds the mark through updates that change nothing, then lets it go", () => {
    const view = watch(rowsOf(1, "testing"));
    view.rerender({ rows: rowsOf(1, "merged") });
    expect(view.result.current.size).toBe(1);
    view.rerender({ rows: rowsOf(1, "merged") });
    expect(view.result.current.size).toBe(1);
    act(() => {
      vi.advanceTimersByTime(HOLD_MS);
    });
    expect(view.result.current.size).toBe(0);
  });

  it("expires each row from its own last change", () => {
    const view = watch(rowsOf(2, "testing"));
    view.rerender({
      rows: [
        { id: "r0", state: "merged" },
        { id: "r1", state: "testing" },
      ],
    });
    const halfHold = HOLD_MS / 2;
    act(() => vi.advanceTimersByTime(halfHold));
    view.rerender({ rows: rowsOf(2, "merged") });
    expect([...view.result.current]).toEqual([
      ["r0", "testing"],
      ["r1", "testing"],
    ]);

    act(() => vi.advanceTimersByTime(halfHold));
    expect([...view.result.current]).toEqual([["r1", "testing"]]);

    act(() => vi.advanceTimersByTime(halfHold));
    expect(view.result.current.size).toBe(0);
  });

  it("restarts only the changed row's hold if it changes again", () => {
    const view = watch(rowsOf(2, "testing"));
    view.rerender({ rows: rowsOf(2, "merged") });
    const halfHold = HOLD_MS / 2;
    act(() => vi.advanceTimersByTime(halfHold));
    view.rerender({
      rows: [
        { id: "r0", state: "failed" },
        { id: "r1", state: "merged" },
      ],
    });

    act(() => vi.advanceTimersByTime(halfHold));
    expect([...view.result.current]).toEqual([["r0", "merged"]]);

    act(() => vi.advanceTimersByTime(halfHold));
    expect(view.result.current.size).toBe(0);
  });

  it("marks up to the cap and none past it", () => {
    const view = watch(rowsOf(BULK_CAP + 5, "testing"));
    view.rerender({
      rows: rowsOf(BULK_CAP, "merged").concat(rowsOf(BULK_CAP + 5, "testing").slice(BULK_CAP)),
    });
    expect(view.result.current.size).toBe(BULK_CAP);
    act(() => {
      vi.advanceTimersByTime(HOLD_MS);
    });
    view.rerender({ rows: rowsOf(BULK_CAP + 5, "failed") });
    expect(view.result.current.size).toBe(0);
  });
});
