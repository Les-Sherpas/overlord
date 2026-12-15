import { expect, test } from "vitest";
import { isOneOf } from "./oneOf";

test("a value is one of the list only when the list holds it", () => {
  const modes = ["every", "step", "at"] as const;
  expect(isOneOf(modes, "step")).toBe(true);
  expect(isOneOf(modes, "never")).toBe(false);
  expect(isOneOf(modes, undefined)).toBe(false);
  expect(isOneOf(modes, null)).toBe(false);
});
