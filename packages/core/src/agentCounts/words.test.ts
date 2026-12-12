import { describe, expect, it } from "vitest";
import { agentCountWords } from "./words";

describe("the agent counts' words", () => {
  it("says each count with its noun, plural but for one", () => {
    const words = agentCountWords({ agents: 1, sessions: 3, subagents: 0 });
    expect(words.line).toBe("3 sessions · 1 agent · 0 subagents");
    expect(words.parts).toEqual([
      { figure: "3", noun: "sessions" },
      { figure: "1", noun: "agent" },
      { figure: "0", noun: "subagents" },
    ]);
  });

  it("spells out what each count holds in the tooltip", () => {
    expect(agentCountWords({ agents: 2, sessions: 1, subagents: 1 }).details).toEqual([
      "1 session in every workspace: main, workers, reviewers, orchestrators",
      "2 agents running: one omp per live session",
      "1 subagent running: the task children of those agents",
    ]);
  });

  it("shows unknown subagents as a question mark, never as 0, and says why", () => {
    const words = agentCountWords({ agents: 2, sessions: 4, subagents: null });
    expect(words.line).toBe("4 sessions · 2 agents · ? subagents");
    expect(words.details[2]).toBe("Subagents unknown: omp's agent mesh does not answer");
  });
});
