import type { HighlightReply, TokenLine } from "@overlord/core/files/highlight/protocol";
import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useHighlight } from "./useHighlight";

const posted = vi.fn();
/** The page's one worker is made on the first request and kept: the first fake made is the one every test talks to. */
let worker: FakeWorker | undefined;

class FakeWorker {
  onmessage: ((event: { data: HighlightReply }) => void) | null = null;
  onerror: (() => void) | null = null;
  constructor() {
    worker ??= this;
  }
  postMessage(message: unknown) {
    posted(message);
  }
}

beforeEach(() => {
  vi.stubGlobal("Worker", FakeWorker);
});

const line = (text: string): TokenLine => [[text, 0]];
const reply = (data: HighlightReply) =>
  act(() => {
    worker?.onmessage?.({ data });
  });
const requestOf = (call: number) => posted.mock.calls[call]?.[0] as { id: number };

describe("useHighlight", () => {
  it("asks the worker for the text's tokens and fills the blocks in as the worker posts them", () => {
    const { result } = renderHook(() => useHighlight("let a = 1;\n", "typescript"));
    expect(result.current).toBeNull();
    expect(posted).toHaveBeenCalledWith({
      id: requestOf(0).id,
      lang: "typescript",
      text: "let a = 1;\n",
    });
    const { id } = requestOf(0);

    reply({ id, index: 1, last: false, lines: [line("second")] });
    expect(result.current).toEqual([undefined, [line("second")]]);
    reply({ id, index: 0, last: true, lines: [line("first")] });
    expect(result.current).toEqual([[line("first")], [line("second")]]);
    // The last block ended the request: a stray reply for it draws nothing.
    reply({ id, index: 2, last: true, lines: [line("stray")] });
    expect(result.current).toHaveLength(2);
  });

  it("leaves the text plain when the worker failed on it", () => {
    const { result } = renderHook(() => useHighlight("x", "json"));
    const { id } = requestOf(0);
    reply({ id, index: 0, last: false, lines: [line("x")] });
    expect(result.current).not.toBeNull();
    reply({ failed: "no grammar", id });
    expect(result.current).toBeNull();
  });

  it("leaves every open request plain when the worker itself crashes", () => {
    const first = renderHook(() => useHighlight("a", "json"));
    const second = renderHook(() => useHighlight("b", "json"));
    reply({ id: requestOf(0).id, index: 0, last: false, lines: [line("a")] });
    expect(first.result.current).not.toBeNull();
    act(() => worker?.onerror?.());
    expect(first.result.current).toBeNull();
    expect(second.result.current).toBeNull();
  });

  it("asks for nothing for a file with no grammar", () => {
    const { result } = renderHook(() => useHighlight("plain", null));
    expect(result.current).toBeNull();
    expect(posted).not.toHaveBeenCalled();
  });

  it("asks for nothing in a browser with no Worker", () => {
    vi.stubGlobal("Worker", undefined);
    const { result } = renderHook(() => useHighlight("let a;", "typescript"));
    expect(result.current).toBeNull();
    expect(posted).not.toHaveBeenCalled();
  });

  it("cancels its request when the text changes, and starts over with no tokens", () => {
    const { result, rerender } = renderHook(({ text }) => useHighlight(text, "json"), {
      initialProps: { text: "{}" },
    });
    const old = requestOf(0).id;
    reply({ id: old, index: 0, last: false, lines: [line("{}")] });
    expect(result.current).not.toBeNull();
    rerender({ text: "[]" });
    expect(posted).toHaveBeenCalledWith({ cancel: true, id: old });
    expect(requestOf(2).id).not.toBe(old);
    expect(result.current).toBeNull();
    // The old request's late block is ignored.
    reply({ id: old, index: 0, last: true, lines: [line("late")] });
    expect(result.current).toBeNull();
  });

  it("never draws the previous text's tokens for a new text, not even for one render", () => {
    const drawn: { text: string; blocks: unknown }[] = [];
    const { rerender } = renderHook(
      ({ text }) => {
        const blocks = useHighlight(text, "json");
        drawn.push({ blocks, text });
        return blocks;
      },
      { initialProps: { text: "{}" } },
    );
    reply({ id: requestOf(0).id, index: 0, last: false, lines: [line("{}")] });
    expect(drawn.at(-1)?.blocks).not.toBeNull();
    rerender({ text: "[]" });
    expect(drawn.some((render) => render.text === "[]" && render.blocks !== null)).toBe(false);
  });

  it("cancels its request when the file goes", () => {
    const { unmount } = renderHook(() => useHighlight("{}", "json"));
    const { id } = requestOf(0);
    unmount();
    expect(posted).toHaveBeenLastCalledWith({ cancel: true, id });
  });
});
