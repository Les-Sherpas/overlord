import { describe, expect, it } from "vitest";
import { DEFAULT_READING, parseReading, storedReadingAfter } from "./reading";

describe("the stored Reading setting", () => {
  it("reads the defaults from nothing or from what is not JSON", () => {
    expect(parseReading(null)).toEqual(DEFAULT_READING);
    expect(parseReading("{nope")).toEqual(DEFAULT_READING);
    expect(parseReading('"l"')).toEqual(DEFAULT_READING);
  });

  it("keeps every field it still understands and defaults the others", () => {
    expect(parseReading(JSON.stringify({ font: "comic", size: "xl", width: "wide" }))).toEqual({
      ...DEFAULT_READING,
      size: "xl",
      width: "wide",
    });
  });

  it("keeps Geist for a stored choice that names no face, and Mono for a new reader", () => {
    expect(parseReading(JSON.stringify({ size: "l" })).font).toBe("geist");
    expect(parseReading(JSON.stringify({ font: "geist" })).font).toBe("geist");
    expect(parseReading(null).font).toBe("mono");
  });

  it("keeps a stored Tight spacing, Normal staying the default and an unknown spacing falling back to it", () => {
    expect(parseReading(JSON.stringify({ spacing: "tight" })).spacing).toBe("tight");
    expect(parseReading(JSON.stringify({ spacing: "relaxed" })).spacing).toBe("relaxed");
    expect(parseReading(JSON.stringify({ spacing: "airy" })).spacing).toBe("normal");
    expect(DEFAULT_READING.spacing).toBe("normal");
  });

  it("reads an older stored choice with no navigator as the navigator off", () => {
    expect(parseReading(JSON.stringify({ size: "l" })).navigator).toBe("off");
    expect(parseReading(JSON.stringify({ navigator: "minimap" })).navigator).toBe("minimap");
    expect(parseReading(JSON.stringify({ navigator: "radar" })).navigator).toBe("off");
  });

  it("reads an older stored choice with no code field as scrolling code", () => {
    expect(parseReading(JSON.stringify({ size: "l" })).code).toBe("scroll");
    expect(parseReading(JSON.stringify({ code: "wrap" })).code).toBe("wrap");
    expect(parseReading(JSON.stringify({ code: "fold" })).code).toBe("scroll");
  });

  it("keeps the XS text size and the Fluid width, and every older size and width", () => {
    expect(parseReading(JSON.stringify({ font: "mono", size: "xs", width: "fluid" }))).toEqual({
      ...DEFAULT_READING,
      size: "xs",
      width: "fluid",
    });
    expect(parseReading(JSON.stringify({ font: "mono", size: "xxs", width: "full" }))).toEqual(
      DEFAULT_READING,
    );
  });

  it("ignores the Prompt size an older version stored", () => {
    const stored = parseReading(JSON.stringify({ font: "mono", prompt: "smallest", size: "l" }));
    expect(stored).toEqual({ ...DEFAULT_READING, size: "l" });
    expect("prompt" in stored).toBe(false);
  });

  it("keeps a stored interface text size apart from the chat's, M for an older choice or an unknown size", () => {
    expect(parseReading(JSON.stringify({ font: "mono", size: "s", ui: "xl" }))).toEqual({
      ...DEFAULT_READING,
      size: "s",
      ui: "xl",
    });
    expect(parseReading(JSON.stringify({ size: "l" })).ui).toBe("m");
    expect(parseReading(JSON.stringify({ ui: "xxl" })).ui).toBe("m");
  });

  it("proposes the next message unless a stored choice turned it off", () => {
    expect(parseReading(JSON.stringify({ size: "s" })).suggest).toBe("on");
    expect(parseReading(JSON.stringify({ suggest: "off" })).suggest).toBe("off");
    expect(parseReading(JSON.stringify({ suggest: "maybe" })).suggest).toBe("on");
  });
});

describe("changing the Reading setting", () => {
  it("applies a change and gives none once every field is back to its default", () => {
    expect(storedReadingAfter(DEFAULT_READING, { size: "l" })).toEqual({
      ...DEFAULT_READING,
      size: "l",
    });
    expect(storedReadingAfter({ ...DEFAULT_READING, size: "l" }, { size: "m" })).toBeNull();
  });
});
