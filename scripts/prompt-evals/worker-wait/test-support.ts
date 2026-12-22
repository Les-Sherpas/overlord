import type { Schema, Tool } from "../scenario.ts";
import { mcpPrefix } from "../scenario.ts";
import { selectionCases } from "./cases.ts";
import { practiceCases } from "./practice-cases.ts";
import { type Case, makeTrace, score, type WaitVerdict, type Witness } from "./score.ts";

const string: Schema = { type: "string" };
const integer: Schema = { type: "integer" };
const boolean: Schema = { type: "boolean" };
const schemas: Record<string, [Record<string, Schema>, string[]]> = {
  subject_block: [
    {
      slug: string,
      case: string,
      target: string,
      name: string,
      clear: string,
      arg: { type: "array", items: string },
    },
    ["slug"],
  ],
  subject_depend: [{ slug: string, on: string, reason: string, clear: boolean }, ["slug", "on"]],
  subject_close: [{ slug: string, note: string }, ["slug"]],
  subject_note: [{ slug: string, text: string }, ["slug", "text"]],
  subject_show: [{ slug: string }, ["slug"]],
  merge_status: [{ json: boolean, repo: string }, []],
  merge_review: [
    { slot: integer, tool: string, head: string, findings: integer, summary: string },
    ["slot", "tool", "head", "findings", "summary"],
  ],
  merge_update: [
    {
      slot: integer,
      ready: boolean,
      hold: boolean,
      reason: string,
      head: string,
      depends: { type: "array", items: string },
    },
    ["slot"],
  ],
  read: [{ path: string, i: string }, ["path"]],
  write: [{ path: string, content: string, i: string }, ["path", "content"]],
};

export function fixture(id: string): Case {
  const row = [...practiceCases, ...selectionCases].find((c) => c.scenario.id === id);
  if (!row) throw new Error(`Unknown fixture: ${id}`);
  return row;
}

export function toolsFor(row: Case): Tool[] {
  return row.scenario.tools.map((tool): Tool => {
    const schema = schemas[tool];
    if (!schema) throw new Error(`Missing offline schema subset for ${tool}`);
    const [properties, required] = schema;
    return {
      name: tool === "read" || tool === "write" ? tool : `${mcpPrefix}${tool}`,
      description:
        "Offline scorer-control schema; live validation uses the rendered native catalogue.",
      inputSchema: { type: "object", properties, required },
    };
  });
}

export function evaluate(row: Case, witness: Witness = row.witness): WaitVerdict {
  const tools = toolsFor(row);
  return score(row.scenario, tools, makeTrace(row.scenario, tools, witness));
}
