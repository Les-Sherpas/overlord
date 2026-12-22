import { NO_VOCAB } from "@overlord/api/vocab";
import { describe, expect, it } from "vitest";
import { titleOf } from "./title";

describe("a page's title", () => {
  it.each([
    ["/tasks", "Tasks"],
    ["/inbox", "Messages"],
    ["/artifacts", "Artifacts"],
    ["/messages", "Messages"],
    ["/processes", "Processes"],
    ["/browser", "Browser"],
    ["/schedules", "Schedules"],
    ["/memory", "Memory"],
    ["/settings", "Settings"],
    ["/", "Chat"],
  ])("%s names its own page", (pathname, page) => {
    expect(titleOf(pathname, "Acme", NO_VOCAB)).toBe(`${page} · Acme · overlord`);
  });

  it("names the tasks' page in the workspace's word for them", () => {
    const vocab = { ticket: { many: "quests", one: "quest" } };
    expect(titleOf("/tasks", null, vocab)).toBe("Quests · overlord");
  });

  it("names the standing roles' page in the workspace's words for them", () => {
    const vocab = { "special-roles": { many: "roles & jobs", one: "role & job" } };
    expect(titleOf("/roles", null, vocab)).toBe("Roles & jobs · overlord");
  });

  it("names a session's chat by the session", () => {
    expect(titleOf("/sessions/Fluffy%20One", null, NO_VOCAB)).toBe("Fluffy One · Chat · overlord");
  });
});
