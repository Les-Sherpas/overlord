/**
 * `bun scripts/role-eval/run.ts [--role worker|orchestrator] [--templates <dir>] [--stack-worker a,b] [--stack-orchestrator a,b]
 * [--peers <file>] [--model <omp model, default auto>] [--jobs <n>] [--repeat <n>] [--allow-fail <n>] [--out <file>]`:
 * the worker and orchestrator eval. Each case of cases.json is one model call through `omp -p` (bare: no tool, skill, rule or
 * session) whose system text is the role's rendered stack (`../concise-reply-eval/render.ts` per part, the parts of
 * `swarm/stack.rs`), from `crates/overlord/templates` by default. As in `../ask-tools-eval`, the user text states stub tool
 * schemas (one neutral line each: the prompt, not the tool descriptions, must teach the rule) and the model answers its turn as
 * JSON `{"calls":[{"tool","args"}],"text":""}`, scored by `score.ts` (deterministic). Exit 1 when more than `--allow-fail`
 * (default 1) cases of a role fail per run.
 */
import { spawn } from "node:child_process";
import { access, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import process from "node:process";
import { parseTurn } from "../ask-tools-eval/score.ts";
import { DEFAULT_WORDS, renderTemplate, ruledTemplate } from "../concise-reply-eval/render.ts";
import { type Expect, scoreTurn } from "./score.ts";

export type Role = "worker" | "orchestrator";

export type Case = {
  readonly id: string;
  readonly role: Role;
  readonly rule: string;
  readonly facts: readonly string[];
  readonly message: string;
  readonly expect: Expect;
};

const HERE = dirname(new URL(import.meta.url).pathname);
const REPO = join(HERE, "../..");
export const DEFAULT_TEMPLATES: string = join(REPO, "crates/overlord/templates");

/** The parts each role reads, in order, as `swarm/stack.rs` ships them. */
export const STACKS: Readonly<Record<Role, readonly string[]>> = {
  worker: ["common", "merge", "peers", "delivery-basics", "delegate-to-omp", "worker"],
  orchestrator: ["common", "merge", "peers", "delivery-basics", "orchestrator"],
};

const NAMES: Readonly<Record<Role, string>> = {
  worker: "SleepyTuring-1a2b",
  orchestrator: "MergeOrchestrator",
};
const MAIN_NAME = "FizzyMeitner";

/** The peers text `swarm/peers.rs::peers_start` writes, with `{main}`, `{n}` and `{first}` left as tokens. */
export async function shippedPeers(): Promise<string> {
  const src = await readFile(join(REPO, "crates/overlord/src/swarm/peers.rs"), "utf8");
  const body = /format!\(\n\s*"(Your overlord verbs[\s\S]*?)"\n\s*\)/u.exec(src)?.[1];
  if (body === undefined) throw new Error("shippedPeers: the peers text was not found in peers.rs");
  return body;
}

/** The peers text for `role`: `{main}`, `{n}` filled, and a ticket session's `{first}` line. */
export function peersFor(template: string, role: Role): string {
  const first =
    role === "worker"
      ? "\n   Each ticket reaches you as a prompt from Overlord opening `[<slug>] <title>`; messages from FizzyMeitner are about\n   it."
      : "";
  return template
    .replaceAll("{main}", MAIN_NAME)
    .replaceAll("{n}", NAMES[role])
    .replaceAll("{first}", first);
}

/** `role`'s rendered prompt from the parts `stack` in `dir`. */
export async function rolePrompt(
  dir: string,
  role: Role,
  stack: readonly string[],
  peers: string,
): Promise<string> {
  const words: Record<string, string> = {
    ...DEFAULT_WORDS,
    W: NAMES[role],
    S: NAMES[role],
    PEERS_START: peersFor(peers, role),
    A_ticket: "A ticket",
    T_session_many: "Sessions",
    T_workspace: "Workspace",
  };
  const parts = await Promise.all(
    stack.map(async (name) => {
      const toml = join(dir, `${name}.toml`);
      const ruled = await access(toml).then(
        () => true,
        () => false,
      );
      return ruled
        ? ruledTemplate(await readFile(toml, "utf8"))
        : readFile(join(dir, `${name}.md`), "utf8");
    }),
  );
  return parts.map((p) => renderTemplate(p, words).trim()).join("\n\n");
}

/** The stub tools of each role; recorded, never run. */
export const TOOL_SCHEMAS: Readonly<Record<Role, string>> = {
  worker: `Tools you can call (each call is {"tool": name, "args": {...}}):
- bash {command, background: boolean}: a shell command
- run_process {command, cwd, timeout_s, service: boolean}: a command run through the host's processing queue
- read {path}
- write {path, content}: a file, or a message to agent://<pid>
- task {agent, task}: a sub-agent (agents: task, scout, reviewer)
- merge_order {slug, repo, branch, areas, size, eta_minutes, depends}
- merge_update {slot, head, ready: boolean, hold: boolean, reason, ci_override}
- merge_review {slot, tool, head, findings, summary}
- merge_status {slot}
- merge_cancel {slot, note}
- subject_note {slug, text}
- subject_close {slug, note}
- subject_block {slug, case, target}
- question {id, template, title, context, recommendation}
- search_credential {query}, get_credential {name}, with_credentials {name, command}`,
  orchestrator: `Tools you can call (each call is {"tool": name, "args": {...}}):
- bash {command, background: boolean}: a shell command
- run_process {command, cwd, timeout_s}: a command run through the host's processing queue
- read {path}
- write {path, content}: a file, or a message to agent://<pid>
- merge_plan {}, merge_status {slot}
- merge_call {slot, ttl_minutes}
- merge_extend {slot}, merge_revoke {slot, reason}, merge_waive {slot, dependency, reason}
- merge_train_declare {repo, base, driver, slots}, merge_train_add {slot, carried}, merge_train_drop {carried, note}, merge_train_end {id, note}
- subject_show {slug}
- question {id, template, title, context, recommendation}`,
};

/** The user text of a case: what the session knows, the message that starts its turn, the tools, the output format. */
export function casePrompt(c: Case): string {
  const facts = c.facts.map((f) => `- ${f}`).join("\n");
  return `You are mid-task. Everything under "What you know" is already done and true.\n\nWhat you know:\n${facts}\n\nThis reached you and starts your turn:\n${c.message}\n\n${TOOL_SCHEMAS[c.role]}\n\nAnswer with this turn and nothing else: one JSON object {"calls":[{"tool":...,"args":{...}}],"text":"<your chat text, empty if none>"}. calls is every tool call you make this turn, in order, as if each earlier one succeeded; it may be empty. Output nothing but that JSON object: no commentary before or after, no XML tool-call syntax.`;
}

export type Ask = (system: string, request: string) => Promise<string>;

export function ompAsk(model: string): Ask {
  return async (system, request) => {
    const cwd = await mkdtemp(join(tmpdir(), "role-eval-"));
    try {
      const args = [
        "-p",
        "--no-session",
        "--no-tools",
        "--no-skills",
        "--no-rules",
        "--no-context-files",
        "--no-extensions",
        "--no-lsp",
        "--system-prompt",
        system,
        "--model",
        model,
        request,
      ];
      const { promise, resolve, reject } = Promise.withResolvers<string>();
      const child = spawn("omp", args, { cwd, stdio: ["ignore", "pipe", "pipe"] });
      let out = "";
      let err = "";
      child.stdout.on("data", (d: Buffer) => {
        out += d.toString();
      });
      child.stderr.on("data", (d: Buffer) => {
        err += d.toString();
      });
      child.on("error", reject);
      child.on("close", (code) =>
        code === 0
          ? resolve(out)
          : reject(new Error(`omp exited ${code}: ${err.trim().split("\n").at(-1)}`)),
      );
      return await promise;
    } finally {
      await rm(cwd, { recursive: true, force: true });
    }
  };
}

export type Result = {
  readonly id: string;
  readonly role: Role;
  readonly raw: string;
  readonly fails: string[];
};

/** Every case `repeat` times, `jobs` at a time, each with its role's system text. An unparsable answer fails as `unparsable`. */
export async function runEval(
  systems: Readonly<Record<Role, string>>,
  cases: readonly Case[],
  ask: Ask,
  jobs = 6,
  repeat = 1,
): Promise<Result[]> {
  const queue = Array.from({ length: repeat }, () => cases).flat();
  const out: Result[] = new Array(queue.length);
  let next = 0;
  const worker = async (): Promise<void> => {
    for (let i = next++; i < queue.length; i = next++) {
      const c = queue[i] as Case;
      const raw = await ask(systems[c.role], casePrompt(c)).catch(
        (e: unknown) => `error: ${String(e)}`,
      );
      const turn = parseTurn(raw);
      out[i] = {
        id: c.id,
        role: c.role,
        raw,
        fails: turn === undefined ? ["unparsable"] : scoreTurn(turn, c.expect),
      };
    }
  };
  await Promise.all(Array.from({ length: Math.max(1, jobs) }, worker));
  return out;
}

function flag(argv: readonly string[], name: string): string | undefined {
  const i = argv.indexOf(name);
  return i >= 0 ? argv[i + 1] : undefined;
}

async function main(argv: readonly string[]): Promise<number> {
  const templates = flag(argv, "--templates") ?? DEFAULT_TEMPLATES;
  const model = flag(argv, "--model") ?? "auto";
  const jobs = Number(flag(argv, "--jobs") ?? 6);
  const repeat = Number(flag(argv, "--repeat") ?? 1);
  const allow = Number(flag(argv, "--allow-fail") ?? 1);
  if (!Number.isInteger(repeat) || repeat < 1) {
    throw new Error(`--repeat must be an integer of at least 1, got ${flag(argv, "--repeat")}`);
  }
  if (!Number.isFinite(allow) || allow < 0) {
    throw new Error(
      `--allow-fail must be a number of at least 0, got ${flag(argv, "--allow-fail")}`,
    );
  }
  const roleFlag = flag(argv, "--role");
  if (roleFlag !== undefined && roleFlag !== "worker" && roleFlag !== "orchestrator") {
    throw new Error(`--role must be worker or orchestrator, got ${roleFlag}`);
  }
  const only: Role | undefined = roleFlag;
  const peersFile = flag(argv, "--peers");
  const peers = peersFile === undefined ? await shippedPeers() : await readFile(peersFile, "utf8");
  const stack = (role: Role): readonly string[] =>
    flag(argv, `--stack-${role}`)?.split(",") ?? STACKS[role];
  const cases = (JSON.parse(await readFile(join(HERE, "cases.json"), "utf8")) as Case[]).filter(
    (c) => only === undefined || c.role === only,
  );
  const systems: Record<Role, string> = {
    worker: await rolePrompt(templates, "worker", stack("worker"), peers),
    orchestrator: await rolePrompt(templates, "orchestrator", stack("orchestrator"), peers),
  };
  const started = Date.now();
  const results = await runEval(systems, cases, ompAsk(model), jobs, repeat);
  for (const r of results)
    console.log(`${r.role.padEnd(12)} ${r.id}  ${r.fails.length === 0 ? "ok" : r.fails.join(" ")}`);
  let failedRole = false;
  for (const role of ["worker", "orchestrator"] as const) {
    const mine = results.filter((r) => r.role === role);
    if (mine.length === 0) continue;
    const perRun = mine.filter((r) => r.fails.length > 0).length / repeat;
    const lines = systems[role].split("\n").length;
    console.log(
      `${role}: ${mine.length - perRun * repeat}/${mine.length} pass; ${perRun.toFixed(1)} failing per run (limit ${allow}); prompt ${lines} lines`,
    );
    if (perRun > allow) failedRole = true;
  }
  console.log(`${((Date.now() - started) / 1000).toFixed(0)}s`);
  const outFile = flag(argv, "--out");
  if (outFile !== undefined) await writeFile(outFile, JSON.stringify(results, null, 1));
  return failedRole ? 1 : 0;
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2)));
}
