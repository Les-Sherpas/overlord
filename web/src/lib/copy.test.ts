import { afterEach, expect, it, vi } from "vitest";
import { copyText } from "./copy";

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
