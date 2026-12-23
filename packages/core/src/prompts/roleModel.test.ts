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

  it("does not misread a literal catalog suffix in a legacy response as an effort", () => {
    const startsOn = "openrouter/gpt-four:high";
    const role = { ...worker, model: { ...worker.model, startsOn } };
    expect(roleModelSummary(role, [startsOn])).toBe(
      "A new worker starts on GPT Four:high; a live one keeps the model it runs.",
    );
  });

  it("uses the exact launch effort even when the display selector names another catalog model", () => {
    const startsOnModel = "openrouter/gpt-four";
    const startsOn = `${startsOnModel}:persistent`;
    const role = {
      ...worker,
      model: { ...worker.model, startsOn, startsOnEffort: "persistent", startsOnModel },
    };
    expect(roleModelSummary(role, [startsOnModel, startsOn])).toBe(
      "A new worker starts on GPT Four at persistent effort; a live one keeps the model it runs.",
    );
  });

  it("reports an unavailable launch instead of treating it as the agent default", () => {
    const role = {
      ...worker,
      model: {
        effort: "high",
        launchError: 'model "p/none" does not support effort "high"',
        model: null,
        startsOn: null,
      },
    } as const;
    expect(roleModelSummary(role, ["p/none"])).toBe(
      'Launch unavailable for a new worker: model "p/none" does not support effort "high". A live one keeps the model it runs.',
    );
  });

  it("keeps a removed literal model's suffix from turning into an effort", () => {
    const startsOn = "openrouter/gpt-four:high";
    const role = { ...worker, model: { ...worker.model, startsOn, startsOnModel: startsOn } };
    expect(roleModelSummary(role, ["openrouter/gpt-four"])).toBe(
      "A new worker starts on GPT Four:high; a live one keeps the model it runs.",
    );
  });
});
