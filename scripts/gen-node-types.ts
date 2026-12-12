// Generates `packages/api/src/node/frame.gen.ts`, the TypeScript types of the node protocol `overlord-node/1`, from the
// committed contract/node/v1/frame.schema.json (itself generated from crates/overlord-node-proto).
// `bun scripts/gen-node-types.ts --write` rewrites it; without the flag it says whether it is out of date.

import { join } from "node:path";
import process from "node:process";
import { compile } from "json-schema-to-typescript";

const ROOT = join(import.meta.dir, "..");
const SCHEMA = join(ROOT, "contract", "node", "v1", "frame.schema.json");
/** The generated file, relative to the repository's root. */
export const OUTPUT = "packages/api/src/node/frame.gen.ts";

/** The text `OUTPUT` must hold for the contract as committed now. */
export async function expectedTypes(): Promise<string> {
  const schema: object = JSON.parse(await Bun.file(SCHEMA).text());
  const body = await compile({ ...schema, title: "Frame" }, "Frame", {
    additionalProperties: false,
    bannerComment: "",
    strictIndexSignatures: true,
    style: { printWidth: 100, semi: true, singleQuote: false, trailingComma: "all" },
    unreachableDefinitions: true,
  });
  const header =
    "// Generated from contract/node/v1/frame.schema.json by scripts/gen-node-types.ts. Do not edit.\n// Regenerate with `just node-schemas`.\n";
  // The root is a type alias, not an interface: the generator names it `undefined` in each definition's comment.
  return `${header}\n${body.replaceAll("`undefined`'s JSON-Schema", "`Frame`'s JSON-Schema")}`;
}

/** Whether the committed `OUTPUT` differs from what the contract generates now. */
export async function isStale(): Promise<boolean> {
  const file = Bun.file(join(ROOT, OUTPUT));
  return !(await file.exists()) || (await file.text()) !== (await expectedTypes());
}

async function main(): Promise<void> {
  if (Bun.argv.includes("--write")) {
    await Bun.write(join(ROOT, OUTPUT), await expectedTypes());
    process.stdout.write(`wrote ${OUTPUT}\n`);
    return;
  }
  if (await isStale()) {
    process.stdout.write(`${OUTPUT} is out of date: run \`just node-schemas\`.\n`);
    process.exitCode = 1;
  }
}

if (import.meta.main) {
  await main();
}
