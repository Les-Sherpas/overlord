import { expect, it } from "vitest";
import { clamp } from "./clamp";

it("holds a value between its bounds", () => {
  expect(clamp(5, 0, 10)).toBe(5);
  expect(clamp(-3, 0, 10)).toBe(0);
  expect(clamp(42, 0, 10)).toBe(10);
});

it("lets the upper bound win when the bounds cross", () => {
  expect(clamp(5, 0, -1)).toBe(-1);
});
