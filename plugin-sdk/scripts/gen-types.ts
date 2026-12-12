// Generates the SDK's types from the committed contract and copies the two schemas it ships.
// `bun plugin-sdk/scripts/gen-types.ts --write` rewrites them; without the flag it lists what is out of date.

import { join } from "node:path";
import process from "node:process";
// biome-ignore lint/correctness/noUndeclaredDependencies: this script runs from the repository root, whose package.json declares it; the SDK declares none so web's workspace install leaves plugin-sdk/node_modules empty.
import { compile } from "json-schema-to-typescript";

const SDK_DIR = join(import.meta.dir, "..");
const SCHEMA_DIR = join(SDK_DIR, "..", "contract", "plugin", "v1");

type Target = {
  /** The contract schema, in contract/plugin/v1. */
  readonly schema: string;
  /** The type the schema's root becomes. */
  readonly root: string;
  /** The generated types, relative to plugin-sdk/. */
  readonly output: string;
  /** The copy of the schema the package exports, relative to plugin-sdk/. */
  readonly copy: string;
};

export const TARGETS: readonly Target[] = [
  {
    copy: "schema/bridge.schema.json",
    output: "src/contract.gen.ts",
    root: "PluginBridge",
    schema: "bridge.schema.json",
  },
  {
    copy: "schema/manifest.schema.json",
    output: "src/manifest.gen.ts",
    root: "ManifestV1",
    schema: "manifest.schema.json",
  },
];

async function generateTypes(target: Target, text: string): Promise<string> {
  const schema: object = JSON.parse(text);
  const body = await compile({ ...schema, title: target.root }, target.root, {
    additionalProperties: false,
    bannerComment: "",
    strictIndexSignatures: true,
    style: { printWidth: 100, semi: true, singleQuote: false, trailingComma: "all" },
    unreachableDefinitions: true,
  });
  const header = `// Generated from contract/plugin/v1/${target.schema} by plugin-sdk/scripts/gen-types.ts. Do not edit.\n// Regenerate with \`just plugin-sdk-gen\`.\n`;
  return `${header}\n${body}`;
}

/** The text each generated file of the SDK must hold for the contract as committed now, keyed by plugin-sdk/ path. */
export async function expectedFiles(): Promise<Record<string, string>> {
  const files: Record<string, string> = {};
  for (const target of TARGETS) {
    const text = await Bun.file(join(SCHEMA_DIR, target.schema)).text();
    files[target.output] = await generateTypes(target, text);
    files[target.copy] = text;
  }
  return files;
}

/** The plugin-sdk/ paths whose committed content differs from what the contract generates now. */
export async function staleFiles(): Promise<string[]> {
  const stale: string[] = [];
  for (const [path, expected] of Object.entries(await expectedFiles())) {
    const file = Bun.file(join(SDK_DIR, path));
    if (!(await file.exists()) || (await file.text()) !== expected) {
      stale.push(path);
    }
  }
  return stale;
}

async function main(): Promise<void> {
  const write = Bun.argv.includes("--write");
  const files = await expectedFiles();
  const stale = await staleFiles();
  if (write) {
    for (const path of stale) {
      await Bun.write(join(SDK_DIR, path), files[path] ?? "");
      process.stdout.write(`wrote plugin-sdk/${path}\n`);
    }
    return;
  }
  if (stale.length > 0) {
    for (const path of stale) {
      process.stdout.write(`plugin-sdk/${path} is out of date\n`);
    }
    process.stdout.write("Run `just plugin-sdk-gen` to regenerate.\n");
    process.exitCode = 1;
  }
}

if (import.meta.main) {
  await main();
}
