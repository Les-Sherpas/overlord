/**
 * `bun scripts/lavish-pin.ts <x.y.z>`: the mechanical half of a lavish-axi pin bump (README "Requirements"), from the
 * repository root. Rewrites packaging/lavish/package.json, regenerates packaging/lavish/package-lock.json with the npm
 * the doctor finds (`$OVERLORD_ROOT/bin`, else `~/.local/share/overlord/bin`, then `PATH`), and writes the version and the
 * lockfile's sha256 into the `npm lavish-axi` row of packaging/pins.lock. Nothing is written unless the new lockfile is
 * v3, pins lavish-axi at the version and gives every package its `integrity`.
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { accessSync, constants, statSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { delimiter, dirname, join } from "node:path";
import process from "node:process";

export const VERSION: RegExp = /^\d+\.\d+\.\d+$/u;
export const NPM_ARGS: readonly string[] = [
  "install",
  "--package-lock-only",
  "--ignore-scripts",
  "--no-audit",
  "--no-fund",
];

export class PinError extends Error {}

export type Options = {
  readonly repo: string;
  readonly root: string;
  readonly version: string;
  readonly env: Readonly<Record<string, string | undefined>>;
};

type LockPackage = {
  readonly version?: unknown;
  readonly integrity?: unknown;
  readonly link?: unknown;
};
type Lock = {
  readonly lockfileVersion?: unknown;
  readonly packages?: Readonly<Record<string, LockPackage>>;
};

function isExecutable(file: string): boolean {
  try {
    accessSync(file, constants.X_OK);
    return statSync(file).isFile();
  } catch {
    return false;
  }
}

/** `<root>/bin/npm`, else the first `PATH` entry holding an executable `npm`. */
export function findNpm(root: string, path: string): string | undefined {
  const folders = [join(root, "bin"), ...path.split(delimiter).filter((entry) => entry !== "")];
  return folders.map((folder) => join(folder, "npm")).find(isExecutable);
}

/** `pins` with the `npm lavish-axi` row's version and checksum replaced; throws when there is no such row. */
export function repinRow(pins: string, version: string, sum: string): string {
  let found = false;
  const text = pins
    .split("\n")
    .map((line) => {
      const fields = line.split(/\s+/u);
      if (fields[0] !== "npm" || fields[1] !== "lavish-axi") {
        return line;
      }
      found = true;
      fields[2] = version;
      fields[3] = sum;
      return fields.join(" ");
    })
    .join("\n");
  if (!found) {
    throw new PinError("packaging/pins.lock has no npm lavish-axi row");
  }
  return text;
}

/** Why `lock` cannot be the lavish lockfile at `version`, or undefined. */
export function lockProblem(lock: Lock, version: string): string | undefined {
  const packages = lock.packages ?? {};
  const sound =
    lock.lockfileVersion === 3 &&
    packages["node_modules/lavish-axi"]?.version === version &&
    Object.entries(packages).every(
      ([path, p]) => path === "" || p.link === true || typeof p.integrity === "string",
    );
  return sound
    ? undefined
    : `the new lockfile does not pin lavish-axi ${version} with an integrity on every package`;
}

async function slurp(path: string): Promise<string> {
  try {
    return await readFile(path, "utf8");
  } catch {
    throw new PinError(`cannot read ${path}: run it from the repository root`);
  }
}

/** Bump the pin to `o.version`; answers the new row's `npm lavish-axi <version> <sha256>`. */
export async function pin(o: Options): Promise<string> {
  if (!VERSION.test(o.version)) {
    throw new PinError(`'${o.version}' is no x.y.z`);
  }
  const dir = join(o.repo, "packaging/lavish");
  const target = {
    lock: join(dir, "package-lock.json"),
    manifest: join(dir, "package.json"),
    pins: join(o.repo, "packaging/pins.lock"),
  };
  const manifest = JSON.parse(await slurp(target.manifest)) as {
    dependencies?: Record<string, string>;
  };
  const lockBefore = await slurp(target.lock);
  const pins = await slurp(target.pins);
  repinRow(pins, o.version, "");
  const path = o.env["PATH"] ?? "";
  const npm = findNpm(o.root, path);
  if (npm === undefined) {
    throw new PinError(
      `no npm in ${join(o.root, "bin")} or on PATH: run overlord doctor --host --fix`,
    );
  }
  manifest.dependencies = { ...manifest.dependencies, "lavish-axi": o.version };
  const manifestText = `${JSON.stringify(manifest, null, 2)}\n`;
  const work = await mkdtemp(join(tmpdir(), "lavish-pin-"));
  try {
    await writeFile(join(work, "package.json"), manifestText);
    await writeFile(join(work, "package-lock.json"), lockBefore);
    const ran = spawnSync(npm, NPM_ARGS, {
      cwd: work,
      encoding: "utf8",
      env: { ...o.env, PATH: `${dirname(npm)}${delimiter}${path}` },
    });
    if (ran.error !== undefined || ran.status !== 0) {
      throw new PinError(`npm install failed: ${(ran.error?.message ?? ran.stderr).trim()}`);
    }
    const lockText = await readFile(join(work, "package-lock.json"), "utf8");
    const problem = lockProblem(JSON.parse(lockText) as Lock, o.version);
    if (problem !== undefined) {
      throw new PinError(problem);
    }
    const sum = createHash("sha256").update(lockText).digest("hex");
    await writeFile(target.manifest, manifestText);
    await writeFile(target.lock, lockText);
    await writeFile(target.pins, repinRow(pins, o.version, sum));
    return `npm lavish-axi ${o.version} ${sum}`;
  } finally {
    await rm(work, { force: true, recursive: true });
  }
}

export async function main(
  argv: readonly string[],
  env: Options["env"],
  cwd: string,
): Promise<number> {
  try {
    const root = env["OVERLORD_ROOT"] ?? join(env["HOME"] ?? homedir(), ".local/share/overlord");
    console.log(await pin({ env, repo: cwd, root, version: argv[0] ?? "" }));
    return 0;
  } catch (e) {
    if (e instanceof PinError) {
      console.error(`lavish-pin: ${e.message}`);
      return 1;
    }
    throw e;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env, process.cwd()));
}
