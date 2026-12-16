/**
 * `bun scripts/lavish-eval/lint.ts [--static] [--lavish <cli.mjs>] [--kit <dir>] [<folder>...]`: the design lint
 * (`just lavish-lint`). Reads every `*.html` of the folders (default: good/, corpus/, bad/ beside this file) and checks
 * the rules of `packaging/lavish/design-block.md` (`rules.ts`; `overflow.ts` with a browser, unless `--static`). A page in
 * `bad/` must fail its own rule, named by the file (`bad/colour.html` fails `colour`), and no other; every other page must
 * fail none. Exits 1 on the first disagreement of any page, naming it.
 *
 * `--lavish` is lavish's own `cli.mjs` (default: the file `<OVERLORD_ROOT>/bin/lavish-axi` links to): its `design`
 * output names the CDN URLs, and its `dist/design/` answers them for the overflow measure. `--kit` is the folder with
 * `theme.css` and its fonts (default: built from web/scripts/artifact-kit.ts into a temporary folder).
 */
import { type SpawnSyncReturns, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { copyFile, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { basename, dirname, join, relative, resolve } from "node:path";
import process from "node:process";
import { pathToFileURL } from "node:url";
import { type Assets, DESIGN_FILES, measureOverflow, parseCdnUrls } from "./overflow.ts";
import { lintStatic } from "./rules.ts";
import { type Finding, RULES } from "./types.ts";

export class LintError extends Error {}

export type Options = {
  readonly env: Readonly<Record<string, string | undefined>>;
  readonly folders: readonly string[];
  readonly kit: string | undefined;
  readonly lavish: string | undefined;
  readonly repo: string;
  readonly staticOnly: boolean;
};

export type Verdict = { readonly ok: boolean; readonly line: string };

const HERE = dirname(new URL(import.meta.url).pathname);
const DEFAULT_FOLDERS: readonly string[] = ["good", "corpus", "bad"].map((f) => join(HERE, f));

/** What `findings` of the page at `path` say: a page of `bad/` fails its own rule and no other, any other fails none. */
export function judge(path: string, findings: readonly Finding[], staticOnly: boolean): Verdict {
  const rules = [...new Set(findings.map((f) => f.rule))].toSorted();
  const detail = findings.map((f) => `${f.rule}: ${f.detail}`).join("; ");
  if (basename(dirname(path)) !== "bad") {
    return rules.length === 0
      ? { line: `ok   ${path}`, ok: true }
      : { line: `FAIL ${path}: ${detail}`, ok: false };
  }
  const want = basename(path, ".html");
  if (staticOnly && want === "overflow") {
    return { line: `skip ${path}: needs the browser`, ok: true };
  }
  return rules.length === 1 && rules[0] === want
    ? { line: `ok   ${path} fails ${want}`, ok: true }
    : {
        line: `FAIL ${path}: expected to fail ${want} alone, got ${rules.join(", ") || "nothing"}: ${detail}`,
        ok: false,
      };
}

async function htmlFiles(folder: string): Promise<string[]> {
  const names = await readdir(folder).catch(() => []);
  return names
    .filter((name) => name.endsWith(".html"))
    .sort()
    .map((name) => join(folder, name));
}

/** lavish's `cli.mjs`: the argument, else the file `<root>/bin/lavish-axi` links to. */
export function lavishCli(o: Options): string {
  const root = o.env["OVERLORD_ROOT"] ?? join(o.env["HOME"] ?? homedir(), ".local/share/overlord");
  const given = o.lavish ?? join(root, "bin/lavish-axi");
  try {
    return realpathSync(resolve(o.repo, given));
  } catch (cause) {
    throw new LintError(
      `no lavish-axi at ${given}: run bun scripts/lavish-install.ts <version> <root>`,
      { cause },
    );
  }
}

function nodeFor(o: Options): string {
  const root = o.env["OVERLORD_ROOT"] ?? join(o.env["HOME"] ?? homedir(), ".local/share/overlord");
  const pinned = join(root, "bin/node");
  const found = existsSync(pinned) ? pinned : Bun.which("node");
  if (found === null) {
    throw new LintError("no node in the runtime's bin/ or on PATH: install node");
  }
  return found;
}

/** The CDN URLs `design` names, each mapped to the file lavish packages for it. */
export function cdnFiles(o: Options): Record<string, string> {
  const cli = lavishCli(o);
  const scratch = mkdtempSync(join(tmpdir(), "lavish-design-"));
  let ran: SpawnSyncReturns<string>;
  try {
    ran = spawnSync(nodeFor(o), [cli, "design"], {
      encoding: "utf8",
      env: {
        HOME: o.env["HOME"] ?? "",
        LAVISH_AXI_NO_OPEN: "1",
        LAVISH_AXI_STATE_DIR: scratch,
        LAVISH_AXI_TELEMETRY: "0",
      },
    });
  } finally {
    rmSync(scratch, { force: true, recursive: true });
  }
  if (ran.status !== 0) {
    throw new LintError(`design: lavish-axi design exited ${ran.status}: ${ran.stderr.trim()}`);
  }
  const files: Record<string, string> = {};
  for (const [key, url] of Object.entries(parseCdnUrls(ran.stdout))) {
    files[url] = join(dirname(cli), "design", DESIGN_FILES[key] ?? "");
  }
  return files;
}

/** The kit folder: `--kit`, else `theme.css` and its fonts written by web/'s own kit module into a temporary folder. */
async function kitFolder(o: Options): Promise<string> {
  if (o.kit !== undefined) {
    return resolve(o.repo, o.kit);
  }
  const module = join(o.repo, "web/scripts/artifact-kit.ts");
  const kit = (await import(pathToFileURL(module).href).catch((cause: unknown) => {
    throw new LintError(`no ${module}: pass --kit <folder holding theme.css>`, { cause });
  })) as {
    fontFiles: () => { name: string; path: string }[];
    kitCss: () => string;
  };
  const folder = mkdtempSync(join(tmpdir(), "lavish-kit-"));
  await writeFile(join(folder, "theme.css"), kit.kitCss());
  for (const font of kit.fontFiles()) {
    await copyFile(font.path, join(folder, font.name));
  }
  return folder;
}

/** Lints every page of `o.folders`; the verdict lines and whether all agree. */
export async function lint(o: Options): Promise<{ lines: string[]; ok: boolean }> {
  const files = (await Promise.all(o.folders.map(htmlFiles))).flat();
  if (files.length === 0) {
    throw new LintError(`no .html file in ${o.folders.join(", ")}`);
  }
  const pages = new Map(
    await Promise.all(files.map(async (f) => [f, await readFile(f, "utf8")] as const)),
  );
  const found = new Map<string, Finding[]>();
  for (const [file, html] of pages) {
    found.set(file, await lintStatic(html));
  }
  let kit: string | undefined;
  if (!o.staticOnly) {
    kit = await kitFolder(o);
    const assets: Assets = { cdn: cdnFiles(o), kit };
    for (const [file, more] of await measureOverflow(pages, assets, o.repo)) {
      found.get(file)?.push(...more);
    }
  }
  if (kit !== undefined && o.kit === undefined) {
    await rm(kit, { force: true, recursive: true });
  }
  const verdicts = files.map((file) =>
    judge(relative(o.repo, file), found.get(file) ?? [], o.staticOnly),
  );
  return { lines: verdicts.map((v) => v.line), ok: verdicts.every((v) => v.ok) };
}

function option(argv: readonly string[], name: string): string | undefined {
  const at = argv.indexOf(name);
  return at < 0 ? undefined : argv[at + 1];
}

export async function main(
  argv: readonly string[],
  env: Options["env"],
  cwd: string,
): Promise<number> {
  const valued = new Set(["--kit", "--lavish"]);
  const folders = argv.filter((a, i) => !(a.startsWith("--") || valued.has(argv[i - 1] ?? "")));
  try {
    const done = await lint({
      env,
      folders: folders.length > 0 ? folders.map((f) => resolve(cwd, f)) : DEFAULT_FOLDERS,
      kit: option(argv, "--kit"),
      lavish: option(argv, "--lavish"),
      repo: resolve(HERE, "../.."),
      staticOnly: argv.includes("--static"),
    });
    console.log(done.lines.join("\n"));
    console.log(
      done.ok ? `lavish-lint: ${RULES.length} rules, all pages agree` : "lavish-lint: FAILED",
    );
    return done.ok ? 0 : 1;
  } catch (e) {
    if (e instanceof LintError) {
      console.error(`lavish-lint: ${e.message}`);
      return 1;
    }
    throw e;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env, process.cwd()));
}
