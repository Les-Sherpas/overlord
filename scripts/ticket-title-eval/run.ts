/**
 * `bun scripts/ticket-title-eval/run.ts [--prompt <file>] [--model <omp model, default claude-haiku-5-5>] [--jobs <n>] [--out <file>]`: the ticket
 * title eval (`just ticket-title-eval`). For each request of cases.json one model call through `omp -p` (bare: no tool,
 * skill, rule or session) whose system text is the `title` parameter's help, `crates/overlord/templates/ticket-title.md`
 * by default (`baseline-prompt.txt` is the help before this eval existed). The titles are wrapped at the Task column's
 * width (`wrap.ts`) and scored (`score.ts`); exit 1 when a title breaks a rule of the help (over 60 characters, 3 lines, parentheses, menu path, rationale, slug, PR number, filler, a key term of its case missing) or more than 4 titles pass 40 characters.
 */
import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import process from "node:process";
import { type Case, type Scored, scoreTitles } from "./score.ts";

export type Ask = (system: string, request: string) => Promise<string>;

const HERE = dirname(new URL(import.meta.url).pathname);
export const DEFAULT_MODEL: string = "claude-haiku-5-5";
export const DEFAULT_PROMPT: string = join(HERE, "../../crates/overlord/templates/ticket-title.md");

/** The system text a dispatching session reads: the parameter's help is the whole of its title guidance. */
export function systemText(help: string): string {
  return `You open a ticket with the overlord \`dispatch\` tool. The user's request below becomes the ticket's body. Reply with the value of the tool's \`title\` parameter and nothing else: one line, no quotes, no Markdown.\n\n\`title\` parameter: ${help.trim()}`;
}

/** The first non-empty line of a model's answer, without surrounding quotes or backticks. */
export function cleanTitle(answer: string): string {
  const line = answer.split("\n").find((l) => l.trim() !== "") ?? "";
  return line
    .trim()
    .replace(/^["'`]+|["'`]+$/gu, "")
    .trim();
}

/** `omp -p` on `request` with `system`, run in a fresh directory so omp discovers no project. */
export function ompAsk(model: string | undefined): Ask {
  return async (system, request) => {
    const cwd = await mkdtemp(join(tmpdir(), "ticket-title-eval-"));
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
        ...(model === undefined ? [] : ["--model", model]),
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

export type Run = {
  readonly cases: readonly Case[];
  readonly titles: readonly string[];
  readonly scored: Scored;
};

/** Ask for every request's title, `jobs` at a time, and score them. */
export async function runEval(
  help: string,
  cases: readonly Case[],
  ask: Ask,
  jobs = 4,
): Promise<Run> {
  const system = systemText(help);
  const titles: string[] = new Array<string>(cases.length).fill("");
  let next = 0;
  async function worker(): Promise<void> {
    while (next < cases.length) {
      const i = next;
      next += 1;
      titles[i] = cleanTitle(await ask(system, cases[i]?.request ?? ""));
    }
  }
  await Promise.all(Array.from({ length: Math.min(jobs, cases.length) }, worker));
  return { cases, titles, scored: scoreTitles(titles, cases) };
}

export function report(run: Run): string {
  const rows = run.scored.verdicts.map(
    (v) =>
      `${String(v.lines)} line(s) ${String(v.chars).padStart(3)}c  ${v.title}${v.hard.length > 0 ? `   <-- ${v.hard.join("; ")}` : ""}`,
  );
  const { average, longest, softOvershoots, score, passed, reason } = run.scored;
  return `${rows.join("\n")}\n\naverage ${average.toFixed(2)} lines, longest ${longest}, ${softOvershoots} over 40 chars, clean ${score.toFixed(1)}/100: ${passed ? "PASS" : `FAIL (${reason})`}\n`;
}

function flag(argv: readonly string[], name: string): string | undefined {
  const at = argv.indexOf(name);
  return at === -1 ? undefined : argv[at + 1];
}

async function main(argv: readonly string[]): Promise<number> {
  const help = await readFile(flag(argv, "--prompt") ?? DEFAULT_PROMPT, "utf8");
  const cases: unknown = JSON.parse(await readFile(join(HERE, "cases.json"), "utf8"));
  if (
    !(
      Array.isArray(cases) &&
      cases.every(
        (c) =>
          typeof c?.request === "string" && Array.isArray(c.must) && c.must.every(Array.isArray),
      )
    )
  ) {
    throw new Error("cases.json must be an array of { request, must: string[][] }");
  }
  const run = await runEval(
    help,
    cases as Case[],
    ompAsk(flag(argv, "--model") ?? DEFAULT_MODEL),
    Number(flag(argv, "--jobs") ?? 4),
  );
  process.stdout.write(report(run));
  const out = flag(argv, "--out");
  if (out !== undefined) {
    await writeFile(out, `${JSON.stringify({ titles: run.titles, ...run.scored }, null, 2)}\n`);
  }
  return run.scored.passed ? 0 : 1;
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2)));
}
