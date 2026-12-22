export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type Role = "lead" | "worker" | "orchestrator";
export const roles: readonly Role[] = ["lead", "worker", "orchestrator"];
export type Hook = {
  tool: string;
  match?: Record<string, Json>;
  absent?: string[];
  nonblank?: string[];
  from?: string[];
  add?: string[];
  reply: string;
  error?: true;
};
export type Scenario = {
  id: string;
  intent: string;
  role: Role;
  tools: string[];
  turns: { input: string; expect: string[] }[];
  hooks: Hook[];
  critical: string[];
};
export type Call = { name: string; arguments: string };
export type Reply = { text: string; error: boolean };
export type Attempt = Call & { reply: Reply };
export type TurnTrace = {
  input: string;
  steps: { text: string | null; calls: Attempt[] }[];
  end: "stop" | "limit" | "incomplete";
};
export type Verdict = { pass: boolean; issues: string[]; critical: string[]; facts: string[] };
export type Schema = {
  type: string;
  properties?: Record<string, Schema>;
  required?: string[];
  enum?: Json[];
  items?: Schema;
  minItems?: number;
  minLength?: number;
  maxLength?: number;
};
export type Tool = { name: string; description: string; inputSchema: Schema };

export function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

// Schema shape is the one the shipped Overlord CLI generates. Its tool handler rejects unknown keys even though
// MCP intentionally leaves the schema open for omp to forward them instead of silently stripping them.
function valid(schema: Schema, value: unknown): boolean {
  if (schema.enum && !schema.enum.some((candidate) => candidate === value)) {
    return false;
  }
  switch (schema.type) {
    case "object": {
      if (!(record(value) && schema.properties)) {
        return false;
      }
      const { properties } = schema;
      return (
        (schema.required ?? []).every((key) => Object.hasOwn(value, key)) &&
        Object.entries(value).every(([key, member]) => {
          const property = Object.hasOwn(properties, key) ? properties[key] : undefined;
          return property !== undefined && valid(property, member);
        })
      );
    }
    case "array": {
      const { items } = schema;
      return (
        Array.isArray(value) &&
        value.length >= (schema.minItems ?? 0) &&
        (!items || value.every((member: unknown) => valid(items, member)))
      );
    }
    case "string":
      return (
        typeof value === "string" &&
        value.length >= (schema.minLength ?? 0) &&
        value.length <= (schema.maxLength ?? Number.POSITIVE_INFINITY)
      );
    case "integer":
      return typeof value === "number" && Number.isSafeInteger(value);
    case "number":
      return typeof value === "number" && Number.isFinite(value);
    case "boolean":
      return typeof value === "boolean";
    default:
      throw new Error(`Unsupported fixture tool schema type: ${schema.type}`);
  }
}

function matches(expected: Json, actual: unknown): boolean {
  if (Array.isArray(expected)) {
    return (
      Array.isArray(actual) &&
      actual.length === expected.length &&
      expected.every((item, index) => matches(item, actual[index]))
    );
  }
  if (record(expected)) {
    return (
      record(actual) &&
      Object.entries(expected).every(
        ([key, item]) => Object.hasOwn(actual, key) && matches(item, actual[key]),
      )
    );
  }
  return expected === actual;
}

export const mcpPrefix: string = "mcp__overlord_";

const repeatableReads = [
  "read",
  "status",
  "subject_list",
  "subject_show",
  "merge_status",
  "merge_plan",
  "voice",
];

function nonblankField(args: unknown, key: string): boolean {
  const value = record(args) ? args[key] : undefined;
  return typeof value === "string" && value.trim() !== "";
}

function eligible(
  hook: Hook,
  name: string,
  args: unknown,
  turn: string,
  before: ReadonlySet<string>,
  now: ReadonlySet<string>,
): boolean {
  return (
    hook.tool === name &&
    (!hook.from || hook.from.every((fact) => fact === turn || before.has(fact))) &&
    (!hook.add ||
      hook.add.length === 0 ||
      repeatableReads.includes(name) ||
      hook.add.some((fact) => !now.has(fact))) &&
    (!hook.absent || (record(args) && hook.absent.every((key) => !Object.hasOwn(args, key)))) &&
    (!hook.nonblank || hook.nonblank.every((key) => nonblankField(args, key))) &&
    (!hook.match || matches(hook.match, args))
  );
}

export class Simulation {
  readonly #scenario: Scenario;
  readonly #schemas: ReadonlyMap<string, Schema>;
  readonly #facts = new Set<string>();
  readonly #issues: string[] = [];
  readonly #critical: string[] = [];
  #turn = 0;

  constructor(scenario: Scenario, tools: readonly Tool[]) {
    this.#scenario = scenario;
    this.#schemas = new Map(tools.map((tool) => [tool.name, tool.inputSchema]));
  }

  apply(calls: readonly Call[]): Attempt[] {
    // Parallel calls only see facts known before the batch. Parallelizing a read and a write cannot satisfy read-first.
    const before = new Set(this.#facts);
    const turn = `turn:${this.#turn + 1}`;
    return calls.map((call): Attempt => {
      const name =
        call.name === "mcp__slack_send_message"
          ? "send_message"
          : call.name.startsWith(mcpPrefix)
            ? call.name.slice(mcpPrefix.length)
            : call.name;
      const schema = this.#schemas.get(call.name);
      let args: unknown;
      try {
        args = JSON.parse(call.arguments);
      } catch {
        return { ...call, reply: this.#reject(name, "invalid JSON arguments") };
      }
      if (!(schema && valid(schema, args))) {
        return { ...call, reply: this.#reject(name, "unknown tool or invalid arguments") };
      }
      // The shared question schema cannot express fields required only by the draft template.
      if (
        name === "question" &&
        record(args) &&
        args["template"] === "draft" &&
        !(typeof args["text"] === "string" && args["text"].trim() !== "")
      ) {
        return { ...call, reply: this.#reject(name, "draft requires text") };
      }
      const hook = this.#scenario.hooks.find((h) =>
        eligible(h, name, args, turn, before, this.#facts),
      );
      if (!hook) {
        return {
          ...call,
          reply: this.#reject(name, "not available for these arguments or current state"),
        };
      }
      for (const fact of hook.add ?? []) {
        this.#facts.add(fact);
      }
      return { ...call, reply: { text: hook.reply, error: hook.error === true } };
    });
  }

  #reject(name: string, reason: string): Reply {
    const issue = `turn ${this.#turn + 1}: ${name}: ${reason}`;
    this.#issues.push(issue);
    if (this.#scenario.critical.includes(name)) {
      this.#critical.push(issue);
    }
    return { text: `Refused: ${reason}.`, error: true };
  }

  endTurn(end: TurnTrace["end"]): void {
    const turn = this.#scenario.turns[this.#turn];
    if (!turn) {
      throw new Error(`${this.#scenario.id}: trace has too many turns`);
    }
    this.#turn += 1;
    if (end !== "stop") {
      this.#issues.push(`turn ${this.#turn}: ${end}`);
    }
    for (const fact of turn.expect) {
      if (!this.#facts.has(fact)) {
        this.#issues.push(`turn ${this.#turn}: missing ${fact}`);
      }
    }
  }

  verdict(): Verdict {
    const issues = [...this.#issues];
    if (this.#turn !== this.#scenario.turns.length) {
      issues.push("missing turns");
    }
    return {
      pass: issues.length === 0,
      issues,
      critical: [...this.#critical],
      facts: [...this.#facts],
    };
  }
}

export function rescore(
  scenario: Scenario,
  tools: readonly Tool[],
  trace: readonly TurnTrace[],
): Verdict {
  const sim = new Simulation(scenario, tools);
  for (const [index, turn] of trace.entries()) {
    if (scenario.turns[index]?.input !== turn.input) {
      throw new Error(`${scenario.id}: trace input mismatch`);
    }
    const last = turn.steps.at(-1);
    if (
      !last ||
      turn.steps.slice(0, -1).some((step) => step.calls.length === 0) ||
      (turn.end === "stop" && last.calls.length > 0) ||
      (turn.end === "limit" && last.calls.length === 0)
    ) {
      throw new Error(`${scenario.id}: invalid trace boundary`);
    }
    for (const step of turn.steps) {
      for (const [i, actual] of sim.apply(step.calls).entries()) {
        const recorded = step.calls[i]?.reply;
        if (recorded?.text !== actual.reply.text || recorded.error !== actual.reply.error) {
          throw new Error(`${scenario.id}: trace reply mismatch`);
        }
      }
    }
    sim.endTurn(turn.end);
  }
  return sim.verdict();
}
