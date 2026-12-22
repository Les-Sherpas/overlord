import process from "node:process";
import { parseSurface, toolsFor } from "../surface.ts";
import { diagnosticCases } from "./corpus.ts";
import { diagnosticLimits, diagnosticPlan } from "./diagnostic-plan.ts";
import { makeDiagnosticTrace, scoreDiagnostic } from "./oracle.ts";

// Native schemas describe what OMP may offer; this smaller list describes what the offline host models.
const allowed = [
  "read",
  "write",
  "subject_show",
  "subject_note",
  "subject_block",
  "subject_close",
  "merge_status",
  "merge_review",
  "merge_update",
];

function digest(value: string): string {
  return new Bun.CryptoHasher("sha256").update(value).digest("hex");
}

const worker = parseSurface(await Bun.stdin.json()).get("worker");
if (!worker) {
  throw new Error("Missing exported Worker surface");
}
const workerSystem = digest(`${worker.prompt}\n\n${worker.instructions}`);
const fullCatalogue = digest(JSON.stringify(worker.tools));
// biome-ignore lint/security/noSecrets: SHA-256 of the public-form synthetic Worker render at the experiment pin
const pinnedSystem = "423a440d8131e913ddf99a04510eb9fa841c4e3c29471868e3bccc53bcb72b5b";
// biome-ignore lint/security/noSecrets: SHA-256 of the exported Worker tool catalogue, not a credential
const pinnedCatalogue = "a21e22ba73970605fc9bec9ecb7f6051043367aa8bfc604d334ed2982fc6210b";
if (workerSystem !== pinnedSystem || fullCatalogue !== pinnedCatalogue) {
  throw new Error(`Unpinned Worker export: system ${workerSystem}, catalogue ${fullCatalogue}`);
}
const plan = diagnosticPlan(
  diagnosticCases.map(({ family, scenario: { id } }) => ({ family, id })),
);
const results = diagnosticCases.map((row) => {
  const { scenario } = row;
  if (
    scenario.role !== "worker" ||
    scenario.tools.some((name) => !allowed.includes(name)) ||
    scenario.hooks.some(({ tool }) => !scenario.tools.includes(tool))
  ) {
    throw new Error(`${scenario.id}: outside offline Worker scope`);
  }
  const tools = toolsFor(scenario, worker);
  const trace = makeDiagnosticTrace(row, tools);
  const steps = trace.reduce((count, turn) => count + turn.steps.length, 0);
  if (steps > diagnosticLimits.requestsPerTrajectory) {
    throw new Error(`${scenario.id}: positive witness exceeds the diagnostic horizon`);
  }
  return {
    id: scenario.id,
    projectedCatalogue: digest(JSON.stringify(tools)),
    steps,
    ...scoreDiagnostic(row, tools, trace),
  };
});
process.stdout.write(
  `${JSON.stringify({
    kind: "offline-catalogue-replay",
    planned: plan.length * 2,
    workerSystem,
    fullCatalogue,
    corpus: digest(
      JSON.stringify(diagnosticCases, (_key, value: unknown) =>
        value instanceof RegExp ? { pattern: value.source, flags: value.flags } : value,
      ),
    ),
    results,
  })}\n`,
);
if (results.some(({ status }) => status !== "passed")) {
  process.exitCode = 1;
}
