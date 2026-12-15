import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { postNotice } from "@/lib/notify";
import { copyText, useCopy } from "./copy";

vi.mock("@/lib/notify", () => ({ postNotice: vi.fn() }));

const original = Object.getOwnPropertyDescriptor(navigator, "clipboard");

afterEach(() => {
  if (original === undefined) {
    Reflect.deleteProperty(navigator, "clipboard");
  } else {
    Object.defineProperty(navigator, "clipboard", original);
  }
});

it("writes the text to the clipboard", async () => {
  const writeText = vi.fn(() => Promise.resolve());
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
  await copyText("hello");
  expect(writeText).toHaveBeenCalledWith("hello");
});

it("rejects, rather than throwing, on a page with no clipboard (not a secure context)", async () => {
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });
  await expect(copyText("hello")).rejects.toThrow("no clipboard");
});

it("tells the failure, rather than throwing, when a copy finds no clipboard", async () => {
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });
  const { result } = renderHook(() => useCopy("Couldn't copy"));
  act(() => result.current.copy("hello"));
  await waitFor(() =>
    expect(postNotice).toHaveBeenCalledWith({
      area: "Clipboard",
      kind: "error",
      title: "Couldn't copy",
    }),
  );
  expect(result.current.copied).toBe(false);
});
