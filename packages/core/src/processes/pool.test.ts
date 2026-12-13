import type { Axis } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { leftSaid, needSaid, poolMeter } from "./pool";

const AXIS: Axis = {
  builds: 4000,
  left: 0,
  measured: 11_000,
  other: 5000,
  reserve: 1800,
  sessions: 2250,
  total: 12_000,
};

describe("a pool meter's breakdown", () => {
  it("has parts that add up to the in-use figure, once, and a budget that adds up to the usable one", () => {
    const m = poolMeter(AXIS, 1000);
    const sum = m.parts.reduce((n, p) => n + Number(p.value), 0);
    expect(Number(m.inUse)).toBeCloseTo(sum, 5);
    expect(m.inUse).toBe("11.3");
    expect(m.parts.map((p) => p.value)).toEqual(["2.3", "4", "5"]);
    expect(m.budget).toEqual([
      { label: "On this Mac", value: "12" },
      { label: "Kept free for macOS", value: "−1.8" },
    ]);
    expect(m.usable).toBe("10.2");
    expect(m.over).toBe(true);
    expect(m.note).not.toBeNull();
  });

  it("keeps parts and total in step when rounding would split them", () => {
    const m = poolMeter({ ...AXIS, builds: 1040, other: 1040, sessions: 1040 }, 1000);
    expect(m.parts.map((p) => p.value)).toEqual(["1.1", "1", "1"]);
    expect(m.inUse).toBe("3.1");
  });

  it("says nothing of a measured lag when the Mac was not measured", () => {
    expect(poolMeter({ ...AXIS, measured: null }, 1000).note).toBeNull();
  });
});

describe("the room left and a price, in the meter's units", () => {
  it("never says more room than there is, nor a smaller price", () => {
    expect(poolMeter({ ...AXIS, left: 3950 }, 1000).left).toBe("3.9");
    expect(leftSaid(2200, 1000)).toBe("2.2");
    expect(leftSaid(999, 1000)).toBe("0.9");
    expect(leftSaid(4096, 1024)).toBe("4");
    expect(needSaid(4000, 1000)).toBe("4");
    expect(needSaid(512, 1024)).toBe("0.5");
    expect(needSaid(1001, 1000)).toBe("1.1");
  });
});
