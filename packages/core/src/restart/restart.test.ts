import { describe, expect, it } from "vitest";
import { pollVerdict } from "./restart";

describe("pollVerdict", () => {
  it("takes a later run for the restarted overlordd only before the deadline", () => {
    expect(pollVerdict(100, 160, 5_000, 90_000)).toBe("back");
    expect(pollVerdict(100, 160, 90_000, 90_000)).toBe("lost");
  });

  it("keeps waiting while the old run still answers or none answers", () => {
    expect(pollVerdict(100, 100, 5_000, 90_000)).toBe("waiting");
    expect(pollVerdict(100, null, 5_000, 90_000)).toBe("waiting");
  });

  it("says none came back once the timeout passed without a new run", () => {
    expect(pollVerdict(100, null, 90_000, 90_000)).toBe("lost");
    expect(pollVerdict(100, 100, 91_000, 90_000)).toBe("lost");
  });
});
