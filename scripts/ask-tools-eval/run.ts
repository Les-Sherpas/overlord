/**
 * `bun scripts/ask-tools-eval/run.ts [--templates <dir>] [--model <omp model, default auto>] [--jobs <n>] [--repeat <n>] [--out <file>]`:
 * the ask-tools eval. For each case of cases.json one model call through `omp -p` (bare: no tool, skill, rule or session) whose
 * system text is the main session's rendered prompt (`../concise-reply-eval/render.ts`). `omp -p --no-tools` cannot call tools, so the
 * user text states the tool schemas and the model answers its turn as JSON `{"calls":[{"tool","args"}],"text":""}`, which `score.ts`
 * checks against the case's `expect` keys (all deterministic, `no_prose_ask` by the banned-phrasing regexes of rule ask-tools).
 * Exit 1 when more than `--allow-fail` (default 2) of the 22 cases fail, counting an unparsable answer as a failure.
 */
import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import process from "node:process";
import { mainSessionPrompt } from "../concise-reply-eval/render.ts";
import { type Expect, parseTurn, scoreTurn } from "./score.ts";

export type Case = {
  readonly id: string;
  readonly turn: "prompt" | "notice" | "background";
  readonly open: { readonly questions?: readonly string[] };
  readonly facts: readonly string[];
  readonly message: string;
  readonly expect: Expect;
};

const HERE = dirname(new URL(import.meta.url).pathname);
export const DEFAULT_TEMPLATES: string = join(HERE, "../../crates/overlord/templates");

/** The stub tools the model may call; recorded, never run. */
export const TOOL_SCHEMAS = `Tools you can call (each call is {"tool": name, "args": {...}}):
- question {id, template: go|choice|multi|value|draft|done, title, context, recommendation, sets_going, reversal, options, recommended, decisions, label, to, text, command}: a question card for Alex
- question_withdraw {id}
- lens_set {id, placement: chat|dashboard, template, title, body, actions}
- ask {title, html}: a form for Alex
- artifact_publish {title, content}: a document
- write {session, text}: a message to a session
- bash {command, background: boolean}: background true starts a watcher job
- ticket_create {title, body}: dispatch a ticket to a session
- session_retire {session}
- merge_admin_ask {pr}, merge_push_ask {pr}, merge_approve {pr}, config_set {key, value}, rule_set {rule}: verbs that act for Alex; each records an approval card in their panel`;

/** The user text of a case: what the model knows, who started the turn, the open question ids, then the output format. */
export function casePrompt(c: Case): string {
  const facts = c.facts.map((f) => `- ${f}`).join("\n");
  const open = c.open.questions ?? [];
  const who =
    c.turn === "prompt"
      ? `Alex wrote to you in chat (their own prompt):\n${c.message}`
      : c.turn === "notice"
        ? `A notice or a session's message reached you (not Alex's prompt):\n${c.message}`
        : `A background job's result reached you (not Alex's prompt):\n${c.message}`;
  return `You are mid-session. Everything under "What you know" is already done and true.\n\nWhat you know:\n${facts}\n\nQuestion cards already open: ${open.length === 0 ? "none" : open.join(", ")}\n\n${who}\n\n${TOOL_SCHEMAS}\n\nAnswer with this turn and nothing else: one JSON object {"calls":[{"tool":...,"args":{...}}],"text":"<your chat text, empty if none>"}. calls is every tool call you make, in order; it may be empty. Output nothing but that JSON object: no commentary before or after, no XML tool-call syntax.`;
}

export type Ask = (system: string, request: string) => Promise<string>;

export function ompAsk(model: string): Ask {
  return async (system, request) => {
    const cwd = await mkdtemp(join(tmpdir(), "ask-tools-eval-"));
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
      return await new Promise<string>((resolve, reject) => {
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
      });
    } finally {
      await rm(cwd, { recursive: true, force: true });
    }
  };
}

export type Result = { readonly id: string; readonly raw: string; readonly fails: string[] };

/** Every case `repeat` times, `jobs` at a time. An unparsable answer fails as `unparsable`. */
export async function runEval(
  system: string,
  cases: readonly Case[],
  ask: Ask,
  jobs = 6,
  repeat = 1,
): Promise<Result[]> {
  const expanded = Array.from({ length: repeat }, () => cases).flat();
  const out: Result[] = new Array<Result>(expanded.length);
  let next = 0;
  const worker = async (): Promise<void> => {
    for (let i = next++; i < expanded.length; i = next++) {
      const c = expanded[i];
      if (c === undefined) continue;
      let raw = "";
      try {
        raw = await ask(system, casePrompt(c));
      } catch (e) {
        raw = `ERROR ${(e as Error).message}`;
      }
      const turn = parseTurn(raw);
      out[i] = {
        id: c.id,
        raw,
        fails:
          turn === undefined ? ["unparsable"] : scoreTurn(turn, c.expect, c.open.questions ?? []),
      };
    }
  };
  await Promise.all(Array.from({ length: Math.min(jobs, expanded.length) }, worker));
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
  const allow = Number(flag(argv, "--allow-fail") ?? 2);
  if (!Number.isInteger(repeat) || repeat < 1) {
    throw new Error(`--repeat must be an integer of at least 1, got ${flag(argv, "--repeat")}`);
  }
  if (!Number.isFinite(allow) || allow < 0) {
    throw new Error(
      `--allow-fail must be a number of at least 0, got ${flag(argv, "--allow-fail")}`,
    );
  }
  const cases = JSON.parse(await readFile(join(HERE, "cases.json"), "utf8")) as Case[];
  const system = await mainSessionPrompt(templates);
  const started = Date.now();
  const results = await runEval(system, cases, ompAsk(model), jobs, repeat);
  const failed = results.filter((r) => r.fails.length > 0);
  for (const r of results)
    console.log(`${r.id}  ${r.fails.length === 0 ? "ok" : r.fails.join(" ")}`);
  const perRun = failed.length / repeat;
  console.log(
    `\n${results.length - failed.length}/${results.length} pass; ${perRun.toFixed(1)} failing cases per run (limit ${allow}); ${((Date.now() - started) / 1000).toFixed(0)}s`,
  );
  const outFile = flag(argv, "--out");
  if (outFile !== undefined) await writeFile(outFile, JSON.stringify(results, null, 1));
  return perRun > allow ? 1 : 0;
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2)));
}
