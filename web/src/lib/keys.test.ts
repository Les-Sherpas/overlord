import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { isSendChord, pageKey, setSingleKeys, useSingleKeys } from "./keys";

const press = (key: string, init: KeyboardEventInit = {}) =>
  new KeyboardEvent("keydown", { key, ...init });

afterEach(() => {
  localStorage.clear();
  document.body.replaceChildren();
});

describe("pageKey", () => {
  it("reads a one-character key while the shortcuts are on, never with Ctrl, Alt or ⌘ held", () => {
    expect(pageKey(press("a"))).toBe(true);
    expect(pageKey(press("/", { shiftKey: true }))).toBe(true);
    expect(pageKey(press("a", { ctrlKey: true }))).toBe(false);
    expect(pageKey(press("a", { altKey: true }))).toBe(false);
    expect(pageKey(press("a", { metaKey: true }))).toBe(false);
  });

  it("reads none once the owner turns the one-character shortcuts off, and reads them again once back on", () => {
    setSingleKeys(false);
    expect(pageKey(press("a"))).toBe(false);
    expect(pageKey(press("/"))).toBe(false);
    setSingleKeys(true);
    expect(pageKey(press("a"))).toBe(true);
  });

  it("reads none while a dialog holds the page", () => {
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    document.body.append(dialog);
    expect(pageKey(press("a"))).toBe(false);
  });
});

describe("the one-character shortcuts switch", () => {
  it("is on until turned off, stored under keys.single, and tells its readers of each flip", () => {
    let flips = 0;
    const { result } = renderHook(() => {
      flips += 1;
      return useSingleKeys();
    });
    expect(result.current).toBe(true);
    act(() => setSingleKeys(false));
    expect(result.current).toBe(false);
    expect(localStorage.getItem("keys.single")).toBe("0");
    act(() => setSingleKeys(true));
    expect(result.current).toBe(true);
    expect(flips).toBeGreaterThan(1);
  });

  it("keeps the choice for this visit when the store refuses", () => {
    const { result } = renderHook(() => useSingleKeys());
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("full");
    });
    act(() => setSingleKeys(false));
    expect(result.current).toBe(false);
    expect(pageKey(press("a"))).toBe(false);
    vi.restoreAllMocks();
    act(() => setSingleKeys(true));
    expect(result.current).toBe(true);
  });

  it("follows another tab's switch", () => {
    const { result } = renderHook(() => useSingleKeys());
    localStorage.setItem("keys.single", "0");
    act(() => {
      window.dispatchEvent(new StorageEvent("storage", { key: "keys.single" }));
    });
    expect(result.current).toBe(false);
    localStorage.removeItem("keys.single");
    act(() => {
      window.dispatchEvent(new StorageEvent("storage", { key: "keys.single" }));
    });
    expect(result.current).toBe(true);
  });
});

describe("isSendChord", () => {
  it("is Enter with ⌘ or Ctrl held, on any keyboard, and nothing else", () => {
    expect(isSendChord(press("Enter", { metaKey: true }))).toBe(true);
    expect(isSendChord(press("Enter", { ctrlKey: true }))).toBe(true);
    expect(isSendChord(press("Enter"))).toBe(false);
    expect(isSendChord(press("Enter", { altKey: true, shiftKey: true }))).toBe(false);
    expect(isSendChord(press("a", { metaKey: true }))).toBe(false);
  });
});
