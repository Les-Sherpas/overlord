/**
 * `bun scripts/lavish-install.ts <x.y.z> <root>`: lavish-axi at any published version into `<root>/tools/lavish-axi-<version>/`
 * with `<root>/bin/lavish-axi` linked to it, the way `overlord doctor --host --fix` lays out the pin, but from a lockfile
 * npm generates now (the contract tests and the design lint of a candidate, `just lavish-upgrade-check`). Nothing under
 * packaging/ is read or written. The lockfile must be v3 and pin the version with an integrity on every package
 * (`lavish-pin.ts`'s check); `npm ci` then installs from it with scripts off, as the doctor does.
 */
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, renameSync, rmSync, symlinkSync } from "node:fs";
import { mkdtemp, readFile, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { delimiter, dirname, join } from "node:path";
import process from "node:process";
import { findNpm, lockProblem, NPM_ARGS, PinError, VERSION } from "./lavish-pin.ts";

const CLI = "node_modules/lavish-axi/dist/cli.mjs";
const CI_ARGS = ["ci", "--omit=dev", "--ignore-scripts", "--no-audit", "--no-fund"];

export type Options = {
  readonly env: Readonly<Record<string, string | undefined>>;
  readonly root: string;
  readonly version: string;
};

function npm(binary: string, args: readonly string[], cwd: string, o: Options): void {
  const path = o.env["PATH"] ?? "";
  const ran = spawnSync(binary, args, {
    cwd,
    encoding: "utf8",
    env: { ...o.env, PATH: `${dirname(binary)}${delimiter}${path}` },
  });
  if (ran.error !== undefined || ran.status !== 0) {
    throw new PinError(`npm ${args[0]} failed: ${(ran.error?.message ?? ran.stderr).trim()}`);
  }
}

/** Installs lavish-axi `o.version` under `o.root`; the path of its `cli.mjs`. A version already there is kept. */
export async function install(o: Options): Promise<string> {
  if (!VERSION.test(o.version)) {
    throw new PinError(`'${o.version}' is no x.y.z`);
  }
  const tools = join(o.root, "tools");
  const dir = join(tools, `lavish-axi-${o.version}`);
  if (!existsSync(dir)) {
    const binary = findNpm(o.root, o.env["PATH"] ?? "");
    if (binary === undefined) {
      throw new PinError(
        `no npm in ${join(o.root, "bin")} or on PATH: run overlord doctor --host --fix`,
      );
    }
    mkdirSync(tools, { recursive: true });
    const work = await mkdtemp(join(tools, "overlord-tool-"));
    try {
      const manifest = {
        dependencies: { "lavish-axi": o.version },
        name: "overlord-lavish",
        private: true,
        version: "0.0.0",
      };
      await writeFile(join(work, "package.json"), `${JSON.stringify(manifest, null, 2)}\n`);
      npm(binary, NPM_ARGS, work, o);
      const problem = lockProblem(
        JSON.parse(await readFile(join(work, "package-lock.json"), "utf8")),
        o.version,
      );
      if (problem !== undefined) {
        throw new PinError(problem);
      }
      npm(binary, CI_ARGS, work, o);
      if (!existsSync(join(work, CLI))) {
        throw new PinError(`lavish-axi ${o.version} holds no ${CLI}`);
      }
      chmodSync(join(work, CLI), 0o755);
      renameSync(work, dir);
    } finally {
      rmSync(work, { force: true, recursive: true });
    }
  }
  mkdirSync(join(o.root, "bin"), { recursive: true });
  const link = join(o.root, "bin/lavish-axi");
  rmSync(link, { force: true });
  symlinkSync(`../tools/lavish-axi-${o.version}/${CLI}`, link);
  return join(dir, CLI);
}

export async function main(argv: readonly string[], env: Options["env"]): Promise<number> {
  try {
    const [version = "", root = join(env["HOME"] ?? homedir(), ".local/share/overlord")] = argv;
    console.log(await install({ env, root, version }));
    return 0;
  } catch (e) {
    if (e instanceof PinError) {
      console.error(`lavish-install: ${e.message}`);
      return 1;
    }
    throw e;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env));
}
