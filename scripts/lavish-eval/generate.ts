/**
 * `bun scripts/lavish-eval/generate.ts --model <openrouter model> [--overlord <path>] [--jobs <n>] [--force] [<id>...]`:
 * the design eval's generator (`just lavish-design-eval`). One model call per prompt of prompts.json, through
 * OpenRouter (`OPENROUTER_API_KEY`). The system text is what an agent reads before it writes an artifact: `overlord lavish
 * design`, then the guidance of each playbook the prompt names (`overlord lavish playbook <id>`, without Overlord's block
 * a second time). The page lands in corpus/<id>.html; one that exists is kept unless `--force`. `lint.ts` judges them.
 */
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import process from "node:process";

export class GenerateError extends Error {}

export const PLAYBOOKS: readonly string[] = [
  "comparison",
  "table",
  "plan",
  "diagram",
  "code",
  "input",
  "explanation",
  "slides",
];

export type Prompt = {
  readonly id: string;
  readonly playbooks: readonly string[];
  readonly prompt: string;
};

const HERE = dirname(new URL(import.meta.url).pathname);
const ENDPOINT = "https://openrouter.ai/api/v1/chat/completions";
const INSTRUCTION =
  "Reply with the artifact as one complete HTML document and nothing else: no Markdown fence, no commentary.";
const ID = /^[a-z0-9]+(?:-[a-z0-9]+)*$/u;
const RULE_LINE = /^---$/mu;
const FENCE = /```(?:html)?\n(?<html>[\s\S]*?)```/u;
const DOCTYPE = /^\s*<!doctype html/iu;

/** The prompts of `raw` (prompts.json); throws naming the first that is malformed. */
export function parsePrompts(raw: unknown): Prompt[] {
  if (!Array.isArray(raw)) {
    throw new GenerateError("prompts.json must be an array");
  }
  const seen = new Set<string>();
  return raw.map((item: unknown, n): Prompt => {
    const o = typeof item === "object" && item !== null ? item : {};
    const id: unknown = Reflect.get(o, "id");
    const playbooks: unknown = Reflect.get(o, "playbooks");
    const prompt: unknown = Reflect.get(o, "prompt");
    if (typeof id !== "string" || !ID.test(id) || seen.has(id)) {
      throw new GenerateError(`prompts[${n}]: id must be a unique kebab-case word`);
    }
    seen.add(id);
    if (
      !Array.isArray(playbooks) ||
      playbooks.length === 0 ||
      !playbooks.every((p) => typeof p === "string" && PLAYBOOKS.includes(p))
    ) {
      throw new GenerateError(
        `${id}: playbooks must be a non-empty list of ${PLAYBOOKS.join(", ")}`,
      );
    }
    if (typeof prompt !== "string" || prompt.trim() === "") {
      throw new GenerateError(`${id}: prompt must be text`);
    }
    return { id, playbooks: playbooks as string[], prompt };
  });
}

/** `overlord lavish playbook`'s output without the design block it starts with (everything after the first `---`). */
export function stripBlock(output: string): string {
  const rule = RULE_LINE.exec(output);
  return rule === null ? output : output.slice(rule.index + rule[0].length).trimStart();
}

/** The system text: the design output, then each playbook's guidance. */
export function systemText(design: string, playbooks: readonly string[]): string {
  return [design.trimEnd(), ...playbooks.map((p) => stripBlock(p).trimEnd())].join("\n\n");
}

/** The HTML document a reply holds, a fence around it removed; throws when it is no document. */
export function extractHtml(reply: string): string {
  const html = (FENCE.exec(reply)?.groups?.["html"] ?? reply).trim();
  if (!DOCTYPE.test(html)) {
    throw new GenerateError(
      "the reply is no HTML document (it does not start with <!doctype html>)",
    );
  }
  return `${html}\n`;
}

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

export type Ask = {
  readonly key: string;
  readonly model: string;
  readonly system: string;
  readonly user: string;
};

/** One chat completion: the text of the first choice; throws with OpenRouter's own message on a refusal. */
export async function complete(ask: Ask, fetcher: Fetch): Promise<string> {
  const response = await fetcher(ENDPOINT, {
    body: JSON.stringify({
      messages: [
        { content: ask.system, role: "system" },
        { content: `${ask.user}\n\n${INSTRUCTION}`, role: "user" },
      ],
      model: ask.model,
    }),
    headers: { authorization: `Bearer ${ask.key}`, "content-type": "application/json" },
    method: "POST",
  });
  const body: unknown = await response.json().catch(() => null);
  const text = (body as { choices?: { message?: { content?: unknown } }[] } | null)?.choices?.[0]
    ?.message?.content;
  if (!response.ok || typeof text !== "string") {
    throw new GenerateError(`OpenRouter ${response.status}: ${JSON.stringify(body)}`);
  }
  return text;
}

export type Options = {
  readonly corpus: string;
  readonly force: boolean;
  readonly jobs: number;
  readonly key: string;
  readonly model: string;
  readonly only: readonly string[];
  readonly prompts: readonly Prompt[];
};

export type Deps = {
  /** `overlord lavish <args>`'s stdout. */
  readonly lavish: (args: readonly string[]) => string;
  readonly fetcher: Fetch;
};

/** Generates the pages that are missing (or all, with `force`); the ids written. */
export async function generate(o: Options, deps: Deps): Promise<string[]> {
  const todo = o.prompts.filter(
    (p) =>
      (o.only.length === 0 || o.only.includes(p.id)) &&
      (o.force || !existsSync(join(o.corpus, `${p.id}.html`))),
  );
  const design = deps.lavish(["design"]);
  const playbooks = new Map(PLAYBOOKS.map((id) => [id, deps.lavish(["playbook", id])] as const));
  await mkdir(o.corpus, { recursive: true });
  const written: string[] = [];
  for (let at = 0; at < todo.length; at += o.jobs) {
    await Promise.all(
      todo.slice(at, at + o.jobs).map(async (p) => {
        const system = systemText(
          design,
          p.playbooks.map((id) => playbooks.get(id) ?? ""),
        );
        const reply = await complete(
          { key: o.key, model: o.model, system, user: p.prompt },
          deps.fetcher,
        );
        try {
          await writeFile(join(o.corpus, `${p.id}.html`), extractHtml(reply));
        } catch (e) {
          throw new GenerateError(`${p.id}: ${e instanceof Error ? e.message : String(e)}`, {
            cause: e,
          });
        }
        written.push(p.id);
      }),
    );
  }
  await writeFile(
    join(o.corpus, "manifest.json"),
    `${JSON.stringify({ model: o.model }, null, 2)}\n`,
  );
  return written.toSorted((a, b) => a.localeCompare(b));
}

function option(argv: readonly string[], name: string): string | undefined {
  const at = argv.indexOf(name);
  return at < 0 ? undefined : argv[at + 1];
}

/** `overlord lavish <args>` run for real; its stdout, or the failure. */
export function runLavish(overlord: string, args: readonly string[]): string {
  const ran = spawnSync(overlord, ["lavish", ...args], { encoding: "utf8" });
  if (ran.error !== undefined || ran.status !== 0) {
    throw new GenerateError(
      `${overlord} lavish ${args.join(" ")}: ${(ran.error?.message ?? ran.stderr).trim()}`,
    );
  }
  return ran.stdout;
}

export async function main(
  argv: readonly string[],
  env: Readonly<Record<string, string | undefined>>,
): Promise<number> {
  try {
    const key = env["OPENROUTER_API_KEY"];
    const model = option(argv, "--model");
    if (key === undefined || key === "") {
      throw new GenerateError("OPENROUTER_API_KEY is not set");
    }
    if (model === undefined) {
      throw new GenerateError("--model <openrouter model> is required");
    }
    const overlord = option(argv, "--overlord") ?? "overlord";
    const valued = new Set(["--model", "--overlord", "--jobs"]);
    const written = await generate(
      {
        corpus: join(HERE, "corpus"),
        force: argv.includes("--force"),
        jobs: Number(option(argv, "--jobs") ?? "4"),
        key,
        model,
        only: argv.filter((a, i) => !(a.startsWith("--") || valued.has(argv[i - 1] ?? ""))),
        prompts: parsePrompts(JSON.parse(await readFile(join(HERE, "prompts.json"), "utf8"))),
      },
      { fetcher: (url, init) => fetch(url, init), lavish: (args) => runLavish(overlord, args) },
    );
    console.log(`generate: ${written.length} page(s) written: ${written.join(", ")}`);
    return 0;
  } catch (e) {
    if (e instanceof GenerateError) {
      console.error(`generate: ${e.message}`);
      return 1;
    }
    throw e;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env));
}
