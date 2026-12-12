import { AuthRefused } from "@overlord/api/auth";
import { describe, expect, it } from "vitest";
import { isUnreachable } from "./unreachable";

describe("an unanswered session check", () => {
  it("is overlordd never answering, not an answer of any status", () => {
    expect(isUnreachable(new AuthRefused(0, "Failed to fetch"))).toBe(true);
    expect(isUnreachable(new TypeError("Failed to fetch"))).toBe(true);
    expect(isUnreachable(new AuthRefused(503, "overlordd is not answering"))).toBe(false);
    expect(isUnreachable(new AuthRefused(500, "boom"))).toBe(false);
  });
});
