import { afterEach, describe, expect, it } from "vitest";
import { isSendChord, pageKey, setSingleKeys } from "./keys";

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

describe("isSendChord", () => {
  it("is Enter with ⌘ or Ctrl held, on any keyboard, and nothing else", () => {
    expect(isSendChord(press("Enter", { metaKey: true }))).toBe(true);
    expect(isSendChord(press("Enter", { ctrlKey: true }))).toBe(true);
    expect(isSendChord(press("Enter"))).toBe(false);
    expect(isSendChord(press("Enter", { altKey: true, shiftKey: true }))).toBe(false);
    expect(isSendChord(press("a", { metaKey: true }))).toBe(false);
  });
});
