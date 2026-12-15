import { describe, expect, it } from "vitest";
import { sessionsWord } from "./sessionsWord";

describe("sessionsWord", () => {
  it("says the count with the singular for one and the plural otherwise", () => {
    expect(sessionsWord(0)).toBe("0 sessions");
    expect(sessionsWord(1)).toBe("1 session");
    expect(sessionsWord(2)).toBe("2 sessions");
  });
});
