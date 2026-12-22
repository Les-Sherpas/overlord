import { expect, it } from "bun:test";
import { diagnosticPlan } from "./diagnostic-plan.ts";

const pairs = Array.from({ length: 4 }, (_, family) =>
  ["open", "done"].map((state) => ({ family: `family-${family}`, id: `${family}-${state}` })),
).flat();

it("pairs each case at both draws with balanced, opposite first arms", () => {
  const blocks = diagnosticPlan(pairs);
  expect(blocks.flatMap((block) => block.arms)).toHaveLength(32);
  expect(diagnosticPlan([...pairs].reverse())).toEqual(blocks);
  for (const { id } of pairs) {
    const matching = blocks.filter((block) => block.id === id);
    expect(matching.map((block) => block.draw)).toEqual([1, 2]);
    const [first, second] = matching.map((block) => block.arms);
    expect(first?.[0]).toBe(second?.[1]);
    expect(first?.[1]).toBe(second?.[0]);
    expect(new Set(first)).toEqual(new Set(["incumbent", "candidate"]));
  }
  for (const draw of [1, 2]) {
    expect(
      blocks.filter((block) => block.draw === draw && block.arms[0] === "incumbent"),
    ).toHaveLength(4);
  }
});

it("refuses an omitted case, a substituted duplicate and an unpaired family", () => {
  expect(() => diagnosticPlan(pairs.slice(0, -1))).toThrow("eight cases");
  const repeated = pairs.slice(0, -1);
  repeated.push(...pairs.slice(0, 1));
  expect(() => diagnosticPlan(repeated)).toThrow("duplicate");
  expect(() =>
    diagnosticPlan(pairs.map((entry, i) => (i === 0 ? { ...entry, family: "split" } : entry))),
  ).toThrow("two-case families");
});
