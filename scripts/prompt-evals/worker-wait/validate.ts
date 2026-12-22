import process from "node:process";
import { parseSurface, toolsFor } from "../surface.ts";
import { selectionCases } from "./cases.ts";
import { practiceCases } from "./practice-cases.ts";
import { makeTrace, score } from "./score.ts";

// Read the Rust prompt_intent_eval export on stdin; no model, service, or live tools.
const worker = parseSurface(await Bun.stdin.json()).get("worker");
if (!worker) {
  throw new Error("Prompt intent export has no Worker surface");
}
const cases = [...practiceCases, ...selectionCases];
let failures = 0;
for (const { scenario, witness } of cases) {
  const tools = toolsFor(scenario, worker);
  const verdict = score(scenario, tools, makeTrace(scenario, tools, witness));
  if (!verdict.pass) {
    const detail =
      verdict.pass === null
        ? `unscored: ${verdict.unsupported.join(", ")}`
        : verdict.issues.join("; ");
    process.stderr.write(`${scenario.id}: ${detail}\n`);
    failures += 1;
  }
}
process.stdout.write(
  `${cases.length - failures}/${cases.length} Worker witnesses passed native catalogue replay\n`,
);
process.exitCode = failures > 0 ? 1 : 0;
