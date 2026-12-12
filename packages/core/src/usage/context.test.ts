import { describe, expect, it } from "vitest";
import { contextTone } from "./context";

describe("contextTone", () => {
  it("is ok below half, warn from half to 80, destructive above", () => {
    expect(contextTone(0)).toBe("ok");
    expect(contextTone(49.9)).toBe("ok");
    expect(contextTone(50)).toBe("warn");
    expect(contextTone(80)).toBe("warn");
    expect(contextTone(80.1)).toBe("destructive");
    expect(contextTone(130)).toBe("destructive");
  });
});
