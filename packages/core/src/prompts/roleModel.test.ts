import { ROLES } from "@overlord/api/testing/roles";
import { describe, expect, it } from "vitest";
import { roleModelSummary } from "./roleModel";

const worker = ROLES.roles.find((r) => r.role === "worker");
if (worker === undefined) {
  throw new Error("Missing worker fixture");
}

describe("roleModelSummary", () => {
  it("says what a new session inherits, not what the live session runs", () => {
    expect(roleModelSummary(worker, ["mimic/claude-opus-5-5"])).toBe(
      "A new worker starts on Claude Opus 5.5 at medium effort; a live one keeps the model it runs.",
    );
  });

  it("does not misread a literal catalog suffix as an effort", () => {
    const startsOn = "openrouter/gpt-four:high";
    const role = { ...worker, model: { ...worker.model, startsOn } };
    expect(roleModelSummary(role, [startsOn])).toBe(
      "A new worker starts on GPT Four; a live one keeps the model it runs.",
    );
  });
});
