/**
 * `bun scripts/concise-reply-eval/run.ts [--templates <dir>] [--model <omp model, default auto>] [--jobs <n>] [--repeat <n>] [--out <file>]`:
 * the concise-reply eval (`just concise-reply-eval`). For each scenario of fixtures.json one model call through `omp -p`
 * (bare: no tool, skill, rule or session) whose system text is the main session's rendered prompt (`render.ts`) from
 * `crates/overlord/templates` by default (`baseline/` holds the templates before this eval existed). The model is told the
 * scenario's facts and the user's request and writes its chat reply; replies are scored by `score.ts`. Exit 1 when the set fails.
 */
import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import process from "node:process";
import { mainSessionPrompt } from "./render.ts";
import { CONTRACT_WORDS, type Must, type ScoredSet, scoreSet } from "./score.ts";

export type Scenario = {
  readonly id: string;
  readonly request: string;
  readonly facts: readonly string[];
  readonly short: string;
  readonly long?: string;
  readonly must: Must;
  readonly detail?: boolean;
  /** Regex the reply's first sentence must match (the answer first, with the right polarity). */
  readonly lead?: string;
  /** The turn is a notice's, not Alex's, and the right output is no text. */
  readonly silent?: boolean;
};

export type Ask = (system: string, request: string) => Promise<string>;

const HERE = dirname(new URL(import.meta.url).pathname);
export const DEFAULT_MODEL: string = "auto";
export const DEFAULT_TEMPLATES: string = join(HERE, "../../crates/overlord/templates");

/** What the model reads as its turn: what its tools and sessions already told it, then the user's message. */
export function scenarioPrompt(s: Scenario): string {
  const facts = s.facts.map((f) => `- ${f}`).join("\n");
  if (s.silent === true) {
    return `You are mid-session. A notice just arrived; this turn is not Alex's, nobody wrote to you. Everything below is already done and true. Write the chat text you output this turn, and nothing else; if the right output is no text at all, output nothing.\n\nWhat you know:\n${facts}\n\nThe notice:\n${s.request}`;
  }
  return `You are mid-session. Alex just wrote to you in chat, so this turn is theirs. Everything below is already done and true: you did the checks, sent the messages, dispatched the tickets and pinned the notes. Write only the chat reply you send Alex now, and nothing else.\n\nWhat you know:\n${facts}\n\nAlex's message:\n${s.request}`;
}

/** The reply as sent: a model's answer without its surrounding blank lines and without the tool-call markup a tool-less (`--no-tools`) model writes when it reaches for a tool: that is an action, not chat text. */
export function cleanReply(answer: string): string {
  return answer
    .replace(/<invoke\b[\s\S]*?<\/invoke>/gu, "")
    .replace(/<system-reminder>[\s\S]*?(?:<\/system-reminder>|$)/gu, "")
    .replace(/<\/?(?:tool_call|function_calls|br|parameter)\b[^>]*>/gu, "")
    .trim();
}

/** `omp -p` on `request` with `system`, run in a fresh directory so omp discovers no project. */
export function ompAsk(model: string): Ask {
  return async (system, request) => {
    const cwd = await mkdtemp(join(tmpdir(), "concise-reply-eval-"));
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
        child.on("close", (code) => {
          if (code === 0) {
            resolve(out);
          } else {
            reject(new Error(`omp exited ${code}: ${err.trim().split("\n").at(-1)}`));
          }
        });
      });
    } finally {
      await rm(cwd, { recursive: true, force: true });
    }
  };
}

export type Run = {
  readonly scenarios: readonly Scenario[];
  readonly replies: readonly string[];
  readonly scored: ScoredSet;
};

/** Ask for every scenario's reply `repeat` times, `jobs` at a time, and score them all. */
export async function runEval(
  system: string,
  scenarios: readonly Scenario[],
  ask: Ask,
  jobs = 4,
  repeat = 1,
): Promise<Run> {
  const expanded = Array.from({ length: repeat }, () => scenarios).flat();
  const replies: string[] = new Array<string>(expanded.length).fill("");
  let next = 0;
  const worker = async (): Promise<void> => {
    for (let i = next++; i < expanded.length; i = next++) {
      const scenario = expanded[i];
      if (scenario !== undefined) {
        replies[i] = cleanReply(await ask(system, scenarioPrompt(scenario)));
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(jobs, expanded.length) }, worker));
  const scored = scoreSet(
    expanded.map((s, i) => ({
      reply: replies[i] ?? "",
      must: s.must,
      detail: s.detail === true,
      lead: s.lead,
      silent: s.silent,
    })),
  );
  return { scenarios: expanded, replies, scored };
}

export function report(run: Run): string {
  const rows = run.replies.map((reply, i) => {
    const r = run.scored.replies[i];
    const flags = [
      ...(r?.violations.map((v) => v.rule) ?? []),
      ...(r?.missing.length ? ["MISSING-FACT"] : []),
    ];
    const head = `${run.scenarios[i]?.id ?? "?"}  ${String(r?.words).padStart(3)}w  ${String(r?.score.toFixed(0)).padStart(3)}  ${flags.join(",") || "ok"}`;
    return `${head}\n    ${reply.replace(/\n/gu, "\n    ")}`;
  });
  const s = run.scored;
  const verdict = s.passed ? "PASS" : `FAIL (${s.reason})`;
  return `${rows.join("\n")}\n\nmean ${s.meanWords.toFixed(1)} words, score ${s.meanScore.toFixed(1)}/100, ${(s.okShare * 100).toFixed(0)}% acceptable, ${(s.completeShare * 100).toFixed(0)}% keep their fact, ${s.hardFails} over the hard limit, ${(s.overContractShare * 100).toFixed(0)}% of ordinary replies over ${CONTRACT_WORDS} words: ${verdict}\n`;
}

function flag(argv: readonly string[], name: string): string | undefined {
  const at = argv.indexOf(name);
  return at === -1 ? undefined : argv[at + 1];
}

export async function loadScenarios(path: string): Promise<Scenario[]> {
  const raw: unknown = JSON.parse(await readFile(path, "utf8"));
  if (!Array.isArray(raw)) {
    throw new Error(`${path}: must be an array of scenarios`);
  }
  return raw as Scenario[];
}

async function main(argv: readonly string[]): Promise<number> {
  const system = await mainSessionPrompt(flag(argv, "--templates") ?? DEFAULT_TEMPLATES);
  const scenarios = await loadScenarios(join(HERE, "fixtures.json"));
  const run = await runEval(
    system,
    scenarios,
    ompAsk(flag(argv, "--model") ?? DEFAULT_MODEL),
    Number(flag(argv, "--jobs") ?? 4),
    Number(flag(argv, "--repeat") ?? 1),
  );
  process.stdout.write(report(run));
  const out = flag(argv, "--out");
  if (out !== undefined) {
    await writeFile(out, `${JSON.stringify({ ...run.scored, texts: run.replies }, null, 2)}\n`);
  }
  return run.scored.passed ? 0 : 1;
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2)));
}
