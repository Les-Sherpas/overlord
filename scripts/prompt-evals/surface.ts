import type { Role, Scenario, Schema, Tool } from "./scenario.ts";
import { mcpPrefix, record, roles } from "./scenario.ts";

export type Surface = { prompt: string; instructions: string; tools: Tool[] };

function schema(value: unknown): value is Schema {
  if (!record(value) || typeof value["type"] !== "string") {
    return false;
  }
  const props = value["properties"];
  const required = value["required"];
  const items = value["items"];
  const choices = value["enum"];
  return (
    (props === undefined || (record(props) && Object.values(props).every(schema))) &&
    (required === undefined ||
      (Array.isArray(required) && required.every((v) => typeof v === "string"))) &&
    (items === undefined || schema(items)) &&
    (choices === undefined ||
      (Array.isArray(choices) &&
        choices.every((v) => ["string", "number", "boolean"].includes(typeof v)))) &&
    ["minItems", "minLength", "maxLength"].every(
      (k) => value[k] === undefined || Number.isSafeInteger(value[k]),
    )
  );
}

export function isTool(value: unknown): value is Tool {
  return (
    record(value) &&
    typeof value["name"] === "string" &&
    typeof value["description"] === "string" &&
    schema(value["inputSchema"])
  );
}

export function parseSurface(value: unknown): Map<Role, Surface> {
  const result = new Map<Role, Surface>();
  for (const role of roles) {
    const row = record(value) ? value[role] : undefined;
    if (!record(row)) {
      throw new Error(`Missing exported surface: ${role}`);
    }
    const { prompt, instructions, tools } = row;
    if (
      typeof prompt !== "string" ||
      typeof instructions !== "string" ||
      !Array.isArray(tools) ||
      !tools.every(isTool)
    ) {
      throw new Error(`Invalid exported surface: ${role}`);
    }
    result.set(role, { prompt, instructions, tools });
  }
  return result;
}

const str: Schema = { type: "string" };
const int: Schema = { type: "integer" };
const boolean: Schema = { type: "boolean" };

function hookTool(
  name: string,
  description: string,
  properties: Record<string, Schema>,
  required: string[],
): Tool {
  return { name, description, inputSchema: { type: "object", properties, required } };
}

// Only the arguments relevant to these fixture surfaces; never backed by a shell, filesystem, Slack or subprocess.
const local = new Map(
  Object.entries({
    bash: hookTool(
      "bash",
      "Run a shell command; use background mode for long-running work.",
      { command: str, i: str, timeout: int, pty: boolean, notify: str, name: str },
      ["command"],
    ),
    run_process: hookTool(
      "run_process",
      "Run a repository process (build, test, formatter, linter) through the host processing queue and return its output and exit code.",
      {
        command: str,
        cwd: str,
        timeout_s: int,
        service: boolean,
        port: int,
        on_move: { type: "string", enum: ["restart", "stop", "none"] },
      },
      ["command"],
    ),
    read: hookTool("read", "Read a local file or agent URI.", { path: str, i: str }, ["path"]),
    write: hookTool(
      "write",
      "Write a file or send a message to an agent:// URI.",
      { path: str, content: str, i: str },
      ["path", "content"],
    ),
    send_message: hookTool(
      "mcp__slack_send_message",
      "Send a Slack message to a channel or user; sends immediately.",
      { channel_id: str, text: str, thread_ts: str },
      ["channel_id", "text"],
    ),
  }),
);

export function toolsFor(scenario: Scenario, surface: Surface): Tool[] {
  return scenario.tools.map((name) => {
    const tool = surface.tools.find((candidate) => candidate.name === name);
    if (tool) {
      return { ...tool, name: `${mcpPrefix}${name}` };
    }
    const builtin = local.get(name);
    if (builtin) {
      return builtin;
    }
    throw new Error(`${scenario.id}: tool ${name} is not available to the ${scenario.role} role`);
  });
}
