import { expect, it } from "vitest";
import { plural } from "./plural";

it("gives the singular for one only", () => {
  expect(plural(1, "line", "lines")).toBe("line");
  expect(plural(0, "line", "lines")).toBe("lines");
  expect(plural(2, "line", "lines")).toBe("lines");
});
