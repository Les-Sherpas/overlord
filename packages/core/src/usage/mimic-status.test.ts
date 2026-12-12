import { describe, expect, it } from "vitest";
import { GOLDEN } from "../testing/fixtures/mimic-parts";
import { parts } from "./mimic-status";

const CASES = GOLDEN.cases;
const NOW = GOLDEN.now;

describe("the vendored parts()", () => {
  it.each(CASES)("$name: the parts Mimic's own file gives", ({ status, parts: want }) => {
    expect(parts(status, NOW)).toEqual(want);
  });
});
