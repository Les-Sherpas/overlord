import type { RoleV1 } from "@overlord/api/client/types.gen";
import { ROLES } from "@overlord/api/testing/roles";
import { describe, expect, it } from "vitest";
import { roleModelView, SAME } from "./roleModel";

const role = (name: RoleV1["role"], model?: RoleV1["model"]): RoleV1 => {
  const found = ROLES.roles.find((r) => r.role === name) as RoleV1;
  return model === undefined ? found : { ...found, model };
};

const LISTED = ["mimic/claude-opus-5-5", "mimic/claude-sonnet-5-5", "openrouter/x/y"];

describe("roleModelView", () => {
  it("says a role following the main session's what a new session of it starts on", () => {
    const view = roleModelView({ listed: LISTED, main: "main session", role: role("worker") });
    expect(view.model).toBe(SAME);
    expect(view.effort).toBe(SAME);
    expect([view.sameModel, view.sameEffort]).toEqual([
      "Same as the main session",
      "Same as the main session",
    ]);
    expect(view.startsOn).toBe(
      "A new worker starts on Claude Opus 5.5 at medium effort; a live one keeps the model it runs.",
    );
  });

  it("distinguishes configured persistent effort from inherited persistent effort", () => {
    const model = {
      effort: null,
      model: "mimic/claude-opus-5-5",
      startsOn: "mimic/claude-opus-5-5:persistent",
    };
    const inherited = roleModelView({
      listed: LISTED,
      main: "main session",
      role: role("worker", model),
    });
    const configured = roleModelView({
      listed: LISTED,
      main: "main session",
      role: role("worker", { ...model, configuredEffort: "persistent" }),
    });
    expect(inherited.effort).toBe(SAME);
    expect(configured.effort).toBe("persistent");
    expect(configured.startsOn).toBe(
      "A new worker starts on Claude Opus 5.5 at persistent effort; a live one keeps the model it runs.",
    );
  });

  it("says the main session's own are not set, and an agent default when nothing names a model", () => {
    const lead = role("lead", { effort: null, model: null, startsOn: null });
    const view = roleModelView({ listed: LISTED, main: "regent", role: lead });
    expect([view.sameModel, view.sameEffort]).toEqual(["Not set", "Not set"]);
    expect(view.startsOn).toBe(
      "A new main session starts on the agent's default model; a live one keeps the model it runs.",
    );
    const worker = roleModelView({ listed: LISTED, main: "regent", role: role("worker") });
    expect(worker.sameModel).toBe("Same as the regent");
  });

  it("offers a role's own model first when the catalog does not list it, and none twice", () => {
    const own = role("orchestrator", {
      effort: "auto",
      model: "custom/model",
      startsOn: "custom/model:auto",
    });
    const view = roleModelView({
      listed: LISTED,
      main: "main session",
      role: own,
    });
    expect(view.groups[0]).toEqual({ items: ["custom/model"], label: "" });
    expect([view.model, view.effort]).toEqual(["custom/model", "auto"]);
    const listed = roleModelView({
      listed: LISTED,
      main: "main session",
      role: role("orchestrator"),
    });
    expect(listed.groups.flatMap((g) => g.items)).toEqual(LISTED);
  });
});
