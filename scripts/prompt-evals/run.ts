import { writeFile } from "node:fs/promises";
import process from "node:process";
import { parseArgs } from "node:util";
import type { Artifact, Row } from "./artifact.ts";
import { cases, digest, parseArtifact, safeArtifact, score, version } from "./artifact.ts";
import { play, sampler } from "./gateway.ts";
import { leadCases } from "./lead.ts";
import { mergeCases } from "./merge.ts";
import type { Role, Scenario } from "./scenario.ts";
import type { Surface } from "./surface.ts";
import { parseSurface, toolsFor } from "./surface.ts";
import { workerCases } from "./worker.ts";

const usage = `Usage (from an Overlord checkout):
  bun scripts/prompt-evals/run.ts live --split tune --source HEAD --model openai-codex/gpt-6-luna --effort low --trials 2 --out <new.json>
  bun scripts/prompt-evals/run.ts replay --split tune <trace.json>
  bun scripts/prompt-evals/run.ts compare --split tune <baseline.json> <candidate.json>
  bun scripts/prompt-evals/run.ts validate --split tune
Holdout: --split holdout --fixtures <private.json>; live tune also accepts --intent <id>.
`;

const opt = { type: "string" } as const;
const { positionals, values } = parseArgs({
  args: process.argv.slice(2),
  allowPositionals: true,
  options: {
    split: opt,
    source: opt,
    model: opt,
    effort: opt,
    trials: opt,
    out: opt,
    fixtures: opt,
    intent: opt,
  },
});

async function fixtures(): Promise<Scenario[]> {
  const tune = cases([...leadCases, ...workerCases, ...mergeCases]);
  const { split, intent, fixtures: privateFile } = values;
  if (split === "tune" && privateFile === undefined) {
    return cases(intent ? tune.filter((f) => f.intent === intent) : tune);
  }
  if (split === "holdout" && privateFile && !intent) {
    const held = cases(await Bun.file(privateFile).json());
    const ids = new Set(tune.map((f) => f.id));
    const expected = new Map(tune.map((f) => [f.intent, f.role]));
    if (
      held.some((f) => ids.has(f.id) || expected.get(f.intent) !== f.role) ||
      new Set(held.map((f) => f.intent)).size !== expected.size
    ) {
      throw new Error("Holdout must be disjoint and cover every tuning intent");
    }
    return held;
  }
  throw new Error("Choose --split tune, or --split holdout with --fixtures");
}

function command(argv: string[]): string {
  const proc = Bun.spawnSync(argv, { stdin: "ignore", stdout: "pipe", stderr: "inherit" });
  if (proc.exitCode !== 0) {
    throw new Error(`${argv[0]} ${argv[1]} exited ${proc.exitCode}`);
  }
  return proc.stdout.toString().trim();
}

function getSurface(): Map<Role, Surface> {
  return parseSurface(
    JSON.parse(
      command([
        "cargo",
        "run",
        "--quiet",
        "--locked",
        "-p",
        "overlord",
        "--example",
        "prompt_intent_eval",
      ]),
    ),
  );
}

type Totals = { pass: number; count: number; criticalTrials: number };
function totals(rows: readonly Row[]): Record<string, Totals> {
  const result = new Map<string, Totals>();
  for (const row of rows) {
    const current = result.get(row.intent) ?? { pass: 0, count: 0, criticalTrials: 0 };
    current.pass += Number(row.verdict.pass);
    current.count += 1;
    current.criticalTrials += Number(row.verdict.critical.length > 0);
    result.set(row.intent, current);
  }
  return Object.fromEntries(result);
}

function summarize(rows: Row[]): void {
  process.stdout.write(
    `${JSON.stringify(
      {
        intents: totals(rows),
        failures: rows
          .filter((r) => !r.verdict.pass)
          .map(({ id, trial, verdict }) => ({
            id,
            trial,
            issues: verdict.issues,
            critical: verdict.critical,
          })),
      },
      null,
      2,
    )}\n`,
  );
}

async function live(selected: Scenario[]): Promise<number> {
  const { model, effort, trials: count, source: ref, out, split } = values;
  const trials = Number(count);
  if (
    !(model?.includes("/") && effort && ref && out && split && Number.isSafeInteger(trials)) ||
    trials < 1 ||
    trials > 12
  ) {
    throw new Error(usage);
  }
  // Source is the checkout being rendered, never a label for a different worktree's prompt.
  const source = command(["git", "rev-parse", "--verify", `${ref}^{commit}`]);
  if (source !== command(["git", "rev-parse", "HEAD"])) {
    throw new Error("--source must resolve to the current checkout HEAD");
  }
  command(["git", "diff", "--quiet", "HEAD", "--", "crates/overlord/templates"]);
  const surface = getSurface();
  const gateway = command(["omp", "--version"]);
  const inputs = selected.flatMap((f) => {
    const role = surface.get(f.role);
    if (!role) {
      throw new Error(`Missing role ${f.role}`);
    }
    const system = `${role.prompt}\n\n${role.instructions}`;
    const tools = toolsFor(f, role);
    const promptHash = digest(system);
    return Array.from({ length: trials }, (_, index) => ({
      f,
      system,
      tools,
      promptHash,
      trial: index + 1,
    }));
  });
  const rows: Row[] = [];
  for (let offset = 0; offset < inputs.length; offset += 4) {
    rows.push(
      ...(await Promise.all(
        inputs
          .slice(offset, offset + 4)
          .map(async ({ f, system, tools, promptHash, trial }): Promise<Row> => {
            try {
              return {
                id: f.id,
                intent: f.intent,
                trial,
                promptHash,
                tools,
                ...(await play({ model, effort }, f, system, tools)),
              };
            } catch (error) {
              throw new Error(
                `${f.id} trial ${trial}: ${error instanceof Error ? error.message : "unrecognized model error"}`,
                { cause: error },
              );
            }
          }),
      )),
    );
  }
  const artifact: Artifact = {
    version,
    kind: "live",
    source,
    split,
    fixtureHash: digest(JSON.stringify(selected)),
    gateway,
    model,
    effort,
    sampler,
    trials,
    rows,
  };
  await writeFile(out, safeArtifact(artifact), { flag: "wx", mode: 0o600 });
  summarize(rows);
  return 0;
}

async function readArtifact(path: string): Promise<Artifact> {
  const artifact = parseArtifact(await Bun.file(path).json());
  if (artifact.split !== values.split) {
    throw new Error("Artifact split does not match --split");
  }
  return artifact;
}

function criticalIncidence(rows: readonly Row[]): Map<string, number> {
  const count = new Map<string, number>();
  for (const { id, verdict } of rows) {
    for (const issue of new Set(verdict.critical)) {
      const key = `${id}: ${issue}`;
      count.set(key, (count.get(key) ?? 0) + 1);
    }
  }
  return count;
}

function compare(before: Artifact, after: Artifact, selected: Scenario[]): number {
  for (const key of [
    "version",
    "split",
    "fixtureHash",
    "gateway",
    "model",
    "effort",
    "sampler",
    "trials",
  ] as const) {
    if (JSON.stringify(before[key]) !== JSON.stringify(after[key])) {
      throw new Error(`Cannot compare different ${key}`);
    }
  }
  const baseRows = score(before, selected);
  const candidateRows = score(after, selected);
  for (const [index, row] of candidateRows.entries()) {
    const base = baseRows[index];
    if (!base || digest(JSON.stringify(base.tools)) !== digest(JSON.stringify(row.tools))) {
      throw new Error(`${row.id}: cannot compare different tool surfaces`);
    }
  }
  const earlier = criticalIncidence(baseRows);
  const criticalRegressions = [...criticalIncidence(candidateRows)].flatMap(([key, candidate]) => {
    const baseline = earlier.get(key) ?? 0;
    return candidate > baseline ? [{ caseAndIssue: key, baseline, candidate }] : [];
  });
  const base = totals(baseRows);
  const candidate = totals(candidateRows);
  const intentDrops = Object.keys(candidate).filter(
    (intent) => (candidate[intent]?.pass ?? 0) < (base[intent]?.pass ?? 0),
  );
  process.stdout.write(
    `${JSON.stringify({ baseline: base, candidate, criticalRegressions, intentDrops }, null, 2)}\n`,
  );
  return Number(criticalRegressions.length > 0 || intentDrops.length > 0);
}

async function main(): Promise<number> {
  const [mode, first, second] = positionals;
  if (mode === "live" && !first) {
    return live(await fixtures());
  }
  if (mode === "replay" && first && !second) {
    summarize(score(await readArtifact(first), await fixtures()));
    return 0;
  }
  if (mode === "compare" && first && second && positionals.length === 3) {
    return compare(await readArtifact(first), await readArtifact(second), await fixtures());
  }
  if (mode === "validate" && !first) {
    const selected = await fixtures();
    const surface = getSurface();
    for (const entry of selected) {
      const role = surface.get(entry.role);
      if (!role) {
        throw new Error(`Missing role ${entry.role}`);
      }
      toolsFor(entry, role);
    }
    process.stdout.write(`${selected.length} fixtures match the rendered role catalogue\n`);
    return 0;
  }
  throw new Error(usage);
}

if (import.meta.main) {
  try {
    process.exitCode = await main();
  } catch (error) {
    process.stderr.write(`${error instanceof Error ? error.message : "Prompt eval failed"}\n`);
    process.exitCode = 2;
  }
}
