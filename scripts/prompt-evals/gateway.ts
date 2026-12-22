import type { Call, Scenario, Tool, TurnTrace, Verdict } from "./scenario.ts";
import { record, Simulation } from "./scenario.ts";

export const sampler = {
  maxSteps: 8,
  timeoutMs: 65_000,
  toolChoice: "auto",
  parallelToolCalls: true,
  strict: false,
} as const;
export type Model = { model: string; effort: string };
type ModelCall = { call: Call; id: string };
type Message =
  | { role: "system" | "user"; content: string }
  | { role: "assistant"; content: string | null; tool_calls?: WireCall[] }
  | { role: "tool"; tool_call_id: string; content: string };
type WireCall = { type: "function"; id: string; function: Call };
type Completion = { model: string; text: string | null; calls: ModelCall[]; finish: string };

function parseCall(value: unknown): ModelCall {
  const fn = record(value) ? value["function"] : undefined;
  if (
    !record(value) ||
    typeof value["id"] !== "string" ||
    !record(fn) ||
    typeof fn["name"] !== "string" ||
    typeof fn["arguments"] !== "string"
  ) {
    throw new Error("Invalid gateway tool call");
  }
  return { id: value["id"], call: { name: fn["name"], arguments: fn["arguments"] } };
}

function parseCompletion(body: Record<string, unknown>): Completion {
  const { model, choices } = body;
  const [choice] = Array.isArray(choices) ? choices : [];
  const message = record(choice) ? choice["message"] : undefined;
  if (
    typeof model !== "string" ||
    !record(choice) ||
    !record(message) ||
    typeof choice["finish_reason"] !== "string"
  ) {
    throw new Error("Invalid gateway completion");
  }
  const { tool_calls: payload, content } = message;
  if (payload !== undefined && !Array.isArray(payload)) {
    throw new Error("Invalid gateway tool calls");
  }
  const calls = (payload ?? []).map(parseCall);
  if (new Set(calls.map(({ id }) => id)).size !== calls.length) {
    throw new Error("Duplicate gateway call ID");
  }
  return {
    model,
    text: typeof content === "string" ? content : null,
    calls,
    finish: choice["finish_reason"],
  };
}

function gatewayBody(text: string): Record<string, unknown> {
  let lines: unknown[];
  try {
    lines = text
      .trim()
      .split("\n")
      .map((line): unknown => JSON.parse(line));
  } catch {
    throw new Error("Invalid JSON from omp auth-gateway");
  }
  const reply = lines.find(
    (line): line is Record<string, unknown> => record(line) && line["id"] === 1,
  );
  if (!reply) {
    throw new Error("No response from omp auth-gateway");
  }
  const { status, body } = reply;
  if (status !== 200 || !record(body)) {
    // Never return arbitrary provider error text; it may include routing or credential details.
    throw new Error(
      `omp auth-gateway request failed (${typeof status === "number" ? status : "no HTTP status"})`,
    );
  }
  return body;
}

async function ask(model: Model, messages: Message[], tools: readonly Tool[]): Promise<Completion> {
  const request = {
    id: 1,
    path: "/v1/chat/completions",
    body: {
      model: model.model,
      reasoning_effort: model.effort,
      tool_choice: sampler.toolChoice,
      parallel_tool_calls: sampler.parallelToolCalls,
      tools: tools.map(({ name, description, inputSchema }) => ({
        type: "function",
        // Codex otherwise makes optional parameters required, which changes CLI flags and defaults.
        function: { name, description, strict: sampler.strict, parameters: inputSchema },
      })),
      messages,
    },
  };
  const proc = Bun.spawn(["omp", "auth-gateway", "stdio"], {
    stdin: new Blob([JSON.stringify(request), "\n"]),
    stdout: "pipe",
    stderr: "ignore",
    signal: AbortSignal.timeout(sampler.timeoutMs),
  });
  const [text, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  if (code !== 0) {
    throw new Error(`omp auth-gateway exited ${code}`);
  }
  return parseCompletion(gatewayBody(text));
}

async function playTurn(
  model: Model,
  messages: Message[],
  tools: readonly Tool[],
  sim: Simulation,
  input: string,
): Promise<TurnTrace> {
  messages.push({ role: "user", content: input });
  const turn: TurnTrace = { input, steps: [], end: "limit" };
  for (let step = 0; step < sampler.maxSteps; step += 1) {
    const completion = await ask(model, messages, tools);
    if (completion.model !== model.model) {
      throw new Error("Gateway served a different model");
    }
    const attempts = sim.apply(completion.calls.map(({ call }) => call));
    turn.steps.push({ text: completion.text, calls: attempts });
    if (attempts.length === 0) {
      turn.end = completion.finish === "stop" ? "stop" : "incomplete";
      if (completion.text) {
        messages.push({ role: "assistant", content: completion.text });
      }
      break;
    }
    messages.push({
      role: "assistant",
      content: completion.text,
      tool_calls: completion.calls.map(({ call, id }) => ({
        type: "function",
        id,
        function: call,
      })),
    });
    for (const [index, attempt] of attempts.entries()) {
      const call = completion.calls[index];
      if (!call) {
        throw new Error("Fixture hook did not answer a tool call");
      }
      messages.push({ role: "tool", tool_call_id: call.id, content: attempt.reply.text });
    }
  }
  sim.endTurn(turn.end);
  return turn;
}

export type Sample = { trace: TurnTrace[]; verdict: Verdict };

export async function play(
  model: Model,
  scenario: Scenario,
  system: string,
  tools: readonly Tool[],
): Promise<Sample> {
  const messages: Message[] = [{ role: "system", content: system }];
  const sim = new Simulation(scenario, tools);
  const trace: TurnTrace[] = [];
  for (const { input } of scenario.turns) {
    trace.push(await playTurn(model, messages, tools, sim, input));
  }
  return { trace, verdict: sim.verdict() };
}
