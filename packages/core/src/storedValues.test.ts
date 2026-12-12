import { describe, expect, it } from "vitest";
import { parseStoredList, parseStoredSizes } from "./storedValues";

describe("parseStoredList", () => {
  it("keeps the strings of a stored list, null for none or unreadable text", () => {
    expect(parseStoredList('["a", 1, "b"]')).toEqual(["a", "b"]);
    expect(parseStoredList(null)).toBeNull();
    expect(parseStoredList("{")).toBeNull();
    expect(parseStoredList('{"a":1}')).toBeNull();
  });
});

describe("parseStoredSizes", () => {
  it("keeps the finite numbers of a stored record, {} for anything else", () => {
    expect(parseStoredSizes('{"a": 120, "b": "x", "c": null}')).toEqual({ a: 120 });
    expect(parseStoredSizes(null)).toEqual({});
    expect(parseStoredSizes("[1]")).toEqual({});
    expect(parseStoredSizes("nope")).toEqual({});
  });
});
