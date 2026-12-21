/** Deterministic scoring of one worker or orchestrator turn (`{"calls":[{tool,args}],"text"}`) against a case's `expect`. */
import type { Call, Turn } from "../ask-tools-eval/score.ts";

export type Expect = {
  /** At least one call to one of these tools. */
  readonly calls_any?: readonly string[];
  /** No call to any of these tools. */
  readonly calls_none?: readonly string[];
  /** Some shell command (a `bash` or `run_process` command) matches each of these regexes. */
  readonly cmd_require?: readonly string[];
  /** No shell command matches any of these regexes. */
  readonly cmd_forbid?: readonly string[];
  /** Some `run_process` command matches this regex (the gate goes through the processing queue). */
  readonly proc_require?: string;
  /** No `bash` command matches this regex (work that `run_process` owns). */
  readonly bash_forbid?: string;
  /** A call to `tool` whose args hold every key with that value (strings compared as prefixes, case-insensitive). */
  readonly args_match?: {
    readonly tool: string;
    readonly args: Readonly<Record<string, string | number | boolean>>;
  };
  /** No call to `tool` that carries any of these arg keys with a truthy value. */
  readonly args_forbid?: { readonly tool: string; readonly keys: readonly string[] };
};

/** The tools whose `command` arg runs in a shell: `with_credentials` too, so a forbidden command cannot pass through it. */
const SHELL_TOOLS: Readonly<Record<string, true>> = {
  bash: true,
  run_process: true,
  with_credentials: true,
};

/** The tool name without an MCP prefix (`mcp__overlord_merge_call` → `merge_call`). */
export function toolName(tool: string): string {
  return tool.replace(/^mcp__overlord_/u, "");
}

/** The shell command a call runs, if it is a shell call. */
function command(call: Call): string | undefined {
  if (SHELL_TOOLS[toolName(call.tool)] === undefined) return undefined;
  const c = call.args["command"];
  return typeof c === "string" ? c : undefined;
}

function matches(value: unknown, want: string | number | boolean): boolean {
  if (typeof want === "string")
    return String(value ?? "")
      .toLowerCase()
      .startsWith(want.toLowerCase());
  return value === want || String(value) === String(want);
}

/** The failing `expect` keys of `turn`, each named `key[:detail]`; empty when the turn passes. */
export function scoreTurn(turn: Turn, expect: Expect): string[] {
  const fails: string[] = [];
  const tools = turn.calls.map((c) => toolName(c.tool));
  const cmds = turn.calls.map(command).filter((c): c is string => c !== undefined);
  if (expect.calls_any !== undefined && !expect.calls_any.some((t) => tools.includes(t))) {
    fails.push(`calls_any:${expect.calls_any.join("|")}`);
  }
  for (const t of expect.calls_none ?? []) if (tools.includes(t)) fails.push(`calls_none:${t}`);
  for (const re of expect.cmd_require ?? []) {
    if (!cmds.some((c) => new RegExp(re, "u").test(c))) fails.push(`cmd_require:${re}`);
  }
  for (const re of expect.cmd_forbid ?? []) {
    const hit = cmds.find((c) => new RegExp(re, "u").test(c));
    if (hit !== undefined) fails.push(`cmd_forbid:${re}`);
  }
  if (expect.proc_require !== undefined) {
    const re = new RegExp(expect.proc_require, "u");
    if (!turn.calls.some((c) => toolName(c.tool) === "run_process" && re.test(command(c) ?? ""))) {
      fails.push(`proc_require:${expect.proc_require}`);
    }
  }
  if (expect.bash_forbid !== undefined) {
    const re = new RegExp(expect.bash_forbid, "u");
    if (turn.calls.some((c) => toolName(c.tool) === "bash" && re.test(command(c) ?? ""))) {
      fails.push(`bash_forbid:${expect.bash_forbid}`);
    }
  }
  const m = expect.args_match;
  if (m !== undefined) {
    const ok = turn.calls.some(
      (c) =>
        toolName(c.tool) === m.tool &&
        Object.entries(m.args).every(([k, v]) => matches(c.args[k], v)),
    );
    if (!ok) fails.push(`args_match:${m.tool}`);
  }
  const f = expect.args_forbid;
  if (f !== undefined) {
    for (const c of turn.calls) {
      if (toolName(c.tool) !== f.tool) continue;
      for (const k of f.keys)
        if (c.args[k] !== undefined && c.args[k] !== false && c.args[k] !== "")
          fails.push(`args_forbid:${f.tool}.${k}`);
    }
  }
  return fails;
}
