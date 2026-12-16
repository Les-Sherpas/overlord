import { DEFAULT_READING, READING_KEY } from "@overlord/core/reading/reading";
import { afterEach, describe, expect, it, vi } from "vitest";
import { applyReading, readingNow, resetReading, setReading } from "./reading";

afterEach(() => {
  resetReading();
});

describe("the stored Reading setting", () => {
  it("stores a change and forgets the key once every field is back to its default", () => {
    setReading({ size: "l" });
    expect(readingNow().size).toBe("l");
    expect(JSON.parse(localStorage.getItem(READING_KEY) ?? "null")).toMatchObject({ size: "l" });
    setReading({ size: "m" });
    expect(localStorage.getItem(READING_KEY)).toBeNull();
  });

  it("stores the interface text size without touching the chat's", () => {
    setReading({ ui: "xs" });
    expect(readingNow()).toEqual({ ...DEFAULT_READING, ui: "xs" });
    expect(JSON.parse(localStorage.getItem(READING_KEY) ?? "null")).toMatchObject({
      size: "m",
      ui: "xs",
    });
    setReading({ ui: "m" });
    expect(localStorage.getItem(READING_KEY)).toBeNull();
  });
});

describe("drawing the Reading setting", () => {
  it("sets an attribute for each field off its default and removes those back on it", () => {
    const root = document.createElement("html");
    applyReading({ ...DEFAULT_READING, size: "xl", spacing: "relaxed" }, root);
    expect(root.getAttribute("data-reading-size")).toBe("xl");
    expect(root.getAttribute("data-reading-spacing")).toBe("relaxed");
    applyReading(DEFAULT_READING, root);
    expect([...root.attributes].map((a) => a.name)).toEqual([]);
  });

  it("draws the interface text size as its own attribute, which index.css maps to --ui-text-scale", () => {
    const root = document.createElement("html");
    applyReading({ ...DEFAULT_READING, ui: "xl" }, root);
    expect(root.getAttribute("data-reading-ui")).toBe("xl");
    expect(root.hasAttribute("data-reading-size")).toBe(false);
    applyReading(DEFAULT_READING, root);
    expect(root.hasAttribute("data-reading-ui")).toBe(false);
  });

  it("is full width by default: Fluid draws no attribute, a capped width draws its own", () => {
    const root = document.createElement("html");
    expect(DEFAULT_READING.width).toBe("fluid");
    applyReading({ ...DEFAULT_READING, size: "xs" }, root);
    expect(root.getAttribute("data-reading-size")).toBe("xs");
    expect(root.hasAttribute("data-reading-width")).toBe(false);
    applyReading({ ...DEFAULT_READING, width: "normal" }, root);
    expect(root.getAttribute("data-reading-width")).toBe("normal");
  });

  it("draws Tight spacing as its attribute, which index.css maps to the tight line height and paragraph gap", () => {
    const root = document.createElement("html");
    applyReading({ ...DEFAULT_READING, spacing: "tight" }, root);
    expect(root.getAttribute("data-reading-spacing")).toBe("tight");
  });

  it("draws wrapping code as its attribute and scrolling code as none", () => {
    const root = document.createElement("html");
    applyReading({ ...DEFAULT_READING, code: "wrap" }, root);
    expect(root.getAttribute("data-reading-code")).toBe("wrap");
    applyReading(DEFAULT_READING, root);
    expect(root.hasAttribute("data-reading-code")).toBe(false);
  });
});

describe("startReading", () => {
  /** A fresh copy of the module, so its once-per-page start runs again. */
  async function started(root: HTMLElement) {
    vi.resetModules();
    const reading = await import("./reading");
    reading.startReading(root);
    return reading;
  }

  it("follows a change another tab stores, and a store cleared there", async () => {
    const root = document.createElement("div");
    await started(root);
    localStorage.setItem(READING_KEY, JSON.stringify({ size: "xl" }));
    window.dispatchEvent(new StorageEvent("storage", { key: READING_KEY }));
    expect(root.getAttribute("data-reading-size")).toBe("xl");
    localStorage.clear();
    window.dispatchEvent(new StorageEvent("storage", { key: null }));
    expect(root.getAttribute("data-reading-size")).toBeNull();
  });

  it("ignores another tab's change to some other key", async () => {
    const root = document.createElement("div");
    await started(root);
    localStorage.setItem(READING_KEY, JSON.stringify({ size: "xl" }));
    window.dispatchEvent(new StorageEvent("storage", { key: "theme" }));
    expect(root.getAttribute("data-reading-size")).toBeNull();
    localStorage.removeItem(READING_KEY);
  });

  it("starts once per page", async () => {
    const root = document.createElement("div");
    const reading = await started(root);
    const listen = vi.spyOn(window, "addEventListener");
    reading.startReading(root);
    reading.startReading(document.createElement("div"));
    expect(listen).not.toHaveBeenCalled();
  });
});
