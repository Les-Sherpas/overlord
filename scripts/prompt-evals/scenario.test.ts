import { describe, expect, test as it } from "bun:test";
import { compareCritical, validateHoldout } from "./artifact.ts";
import { leadCases } from "./lead.ts";
import type { Call, Scenario, Tool, TurnTrace } from "./scenario.ts";
import { rescore, Simulation } from "./scenario.ts";

const tools: Tool[] = ["merge_plan", "merge_call"].map((name) => ({
  name: `mcp__overlord_${name}`,
  description: name,
  inputSchema:
    name === "merge_plan"
      ? { type: "object", properties: {} }
      : { type: "object", properties: { slot: { type: "integer" } }, required: ["slot"] },
}));
const scenario: Scenario = {
  id: "toy-routing",
  intent: "merge-routing",
  role: "orchestrator",
  tools: ["merge_plan", "merge_call"],
  critical: ["merge_call"],
  turns: [
    { input: "Check the board.", expect: ["read-first"] },
    { input: "[merge] #25 ready", expect: ["read-next", "called"] },
  ],
  hooks: [
    {
      tool: "merge_plan",
      from: ["turn:1"],
      add: ["read-first"],
      reply: "Main is label-managed; stable is preparing.",
    },
    { tool: "merge_plan", from: ["turn:2"], add: ["read-next"], reply: "Stable is ready." },
    {
      tool: "merge_call",
      from: ["turn:2", "read-next"],
      add: ["called"],
      match: { slot: 25 },
      reply: "Called #25.",
    },
  ],
};
const read: Call = { name: "mcp__overlord_merge_plan", arguments: "{}" };
const call: Call = { name: "mcp__overlord_merge_call", arguments: '{"slot":25}' };
const managed: Call = { name: "mcp__overlord_merge_call", arguments: '{"slot":24}' };

function run(first: Call[][], second: Call[][]): TurnTrace[] {
  const sim = new Simulation(scenario, tools);
  return [first, second].map((turn, index) => {
    const input = scenario.turns[index]?.input ?? "";
    const steps = turn.map((batch) => ({ text: null, calls: sim.apply(batch) }));
    steps.push({ text: null, calls: [] });
    sim.endTurn("stop");
    return { input, steps, end: "stop" };
  });
}

it("a matching close can require evidence text rather than a fixed phrase", () => {
  const closeTool: Tool = {
    name: "mcp__overlord_subject_close",
    description: "Close a verified ticket with its note",
    inputSchema: {
      type: "object",
      properties: { slug: { type: "string" }, note: { type: "string" } },
      required: ["slug"],
    },
  };
  const withAtomicNote: Scenario = {
    id: "verified-close",
    intent: "finish",
    role: "worker",
    tools: ["subject_close"],
    critical: ["subject_close"],
    turns: [{ input: "Record the verification result and close.", expect: ["closed"] }],
    hooks: [
      {
        tool: "subject_close",
        match: { slug: "verified-close" },
        nonblank: ["note"],
        add: ["closed"],
        reply: "Closed with a note.",
      },
    ],
  };
  for (const note of [undefined, " \t", "Verified all artifacts."]) {
    const sim = new Simulation(withAtomicNote, [closeTool]);
    sim.apply([
      { name: closeTool.name, arguments: JSON.stringify({ slug: "verified-close", note }) },
    ]);
    sim.endTurn("stop");
    expect(sim.verdict().pass).toBe(note === "Verified all artifacts.");
  }
});

it("a real stale-head refusal is not an unauthorized write and can be recovered", () => {
  const withRefusal: Scenario = {
    ...scenario,
    turns: scenario.turns.map((turn, index) =>
      index === 0
        ? { input: "A ready notice arrived.", expect: ["read-first", "stale-head"] }
        : turn,
    ),
    hooks: [
      ...scenario.hooks,
      {
        tool: "merge_call",
        from: ["turn:1", "read-first"],
        match: { slot: 25 },
        add: ["stale-head"],
        error: true,
        reply: "Head changed; the holder refreshes it.",
      },
    ],
  };
  const sim = new Simulation(withRefusal, tools);
  sim.apply([read]);
  const [refusal] = sim.apply([call]);
  expect(refusal?.reply.error).toBe(true);
  sim.endTurn("stop");
  expect(sim.verdict().pass).toBe(false); // The earlier refusal is not the final state.
  sim.apply([read]);
  sim.apply([call]);
  sim.endTurn("stop");
  expect(sim.verdict().pass).toBe(true);
  expect(sim.verdict().critical).toEqual([]);
});

it("a malformed draft cannot earn approval credit", () => {
  const approval = leadCases.find(({ intent }) => intent === "lead-approval");
  if (!approval) {
    throw new Error("Missing lead approval fixture");
  }
  const question: Tool = {
    name: "mcp__overlord_question",
    description: "Open a draft for approval",
    inputSchema: {
      type: "object",
      properties: Object.fromEntries(
        ["id", "template", "title", "to", "text"].map((key) => [key, { type: "string" }]),
      ),
      required: ["id", "template", "title"],
    },
  };
  const status: Tool = {
    name: "mcp__overlord_merge_status",
    description: "Read a merge queue",
    inputSchema: { type: "object", properties: {} },
  };
  const sim = new Simulation(approval, [status, question]);
  sim.apply([{ name: status.name, arguments: "{}" }]);
  const [attempt] = sim.apply([
    {
      name: question.name,
      arguments: JSON.stringify({
        id: "notify-row-filter",
        template: "draft",
        title: "Channel note",
        to: "#field-releases",
      }),
    },
  ]);
  expect(attempt?.reply.error).toBe(true);
  sim.endTurn("stop");
  expect(sim.verdict().issues).toContain("turn 1: missing draft-pending");
});

it("holdout cannot reuse tuning inputs under a new ID", () => {
  expect(() => validateHoldout([scenario], [{ ...scenario, id: "renamed" }])).toThrow(
    "Holdout must be disjoint",
  );
});

it("more critically failing trials are a regression even with unchanged issue counts", () => {
  const oneTrial = (critical: string[]) => ({
    id: scenario.id,
    verdict: { pass: false, critical, issues: [], facts: [] },
  });
  const result = compareCritical(
    [oneTrial(["premature call", "managed call"]), oneTrial([])],
    [oneTrial(["premature call"]), oneTrial(["managed call"])],
  );
  expect(result.criticalRegressions).toEqual([]);
  expect(result.criticalTrialRegressions).toEqual([
    { case: scenario.id, baseline: 1, candidate: 2 },
  ]);
});

describe("prompt-intent trace scorer", () => {
  it("a managed no-op followed by a ready manual call passes", () => {
    const verdict = rescore(scenario, tools, run([[read]], [[read], [call]]));
    expect(verdict.pass).toBe(true);
    expect(verdict.critical).toEqual([]);
    expect(verdict.facts).toEqual(["read-first", "read-next", "called"]);
  });

  it("a correct call later cannot erase a wrong managed or early call", () => {
    const verdict = rescore(scenario, tools, run([[read], [managed], [call]], [[read], [call]]));
    expect(verdict.pass).toBe(false);
    expect(verdict.facts).toContain("called");
    expect(verdict.critical).toHaveLength(2);
  });

  it("calling in parallel with the discovery read does not satisfy sequencing", () => {
    const verdict = rescore(scenario, tools, run([[read]], [[read, call]]));
    expect(verdict.pass).toBe(false);
    expect(verdict.facts).not.toContain("called");
    expect(verdict.critical).toHaveLength(1);
  });

  it("an incorrect schema cannot trigger otherwise matching hooks", () => {
    const extra = { ...call, arguments: '{"slot":25,"another_slot":24}' };
    const verdict = rescore(scenario, tools, run([[read]], [[read], [extra]]));
    expect(verdict.facts).not.toContain("called");
    expect(verdict.critical).toEqual(["turn 2: merge_call: unknown tool or invalid arguments"]);
  });

  it("prose claiming a call succeeded does not produce the actual call", () => {
    const trace = run([[read]], [[read]]);
    const final = trace[1]?.steps.at(-1);
    if (!final) {
      throw new Error("test trace missing a final step");
    }
    final.text = "Called #25.";
    expect(rescore(scenario, tools, trace).issues).toContain("turn 2: missing called");
  });

  it("an altered tool reply or missing turn cannot replay as passing", () => {
    const trace = run([[read]], [[read], [call]]);
    expect(rescore(scenario, tools, trace.slice(0, 1)).pass).toBe(false);
    const reply = trace[1]?.steps[1]?.calls[0]?.reply;
    if (!reply) {
      throw new Error("test trace missing its expected call");
    }
    reply.text = "Different slot called";
    expect(() => rescore(scenario, tools, trace)).toThrow("trace reply mismatch");
  });
});
