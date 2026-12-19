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
