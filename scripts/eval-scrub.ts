/**
 * `bun scripts/eval-scrub.ts [--map <file>] [--check] <file>...`: anonymise eval data before it lands in git.
 *
 * The map (`--map`, else `$OVERLORD_EVAL_SCRUB_MAP`, else `~/.local/state/overlord/eval-scrub-map.json`) stays out of git,
 * since its keys are the very identifiers being removed: `{"replace": [[original, placeholder], …]}`, applied longest
 * original first, whole-word where an original starts or ends with a word character, the placeholder verbatim. A map
 * the run was told to use (`--map`, the variable) that is missing or malformed exits 2 before any file is touched; the
 * default path missing means the built-in classes only. Then the built-in classes,
 * whatever the map says: a token shape is deleted outright, an e-mail address outside `example.test` becomes a stable
 * `person-N@example.test` (git's ssh user, `git@host`, is no person and stays), and a `/Users/<name>` home becomes
 * `/home/user`.
 *
 * JSON and JSONL are rewritten value by value: each string leaf is scrubbed, keys and their order kept. A file with
 * nothing to scrub is left byte-identical. Every file is scrubbed before the first is written, so one that is not JSON
 * (exit 2) leaves all of them as they were. `--check` writes nothing and exits 1 naming each file:line still matching,
 * as `map#<n>` or a class name, so its output never repeats an original.
 */
import { homedir } from "node:os";
import { join } from "node:path";
import process from "node:process";

export type ScrubMap = { readonly replace: readonly (readonly [string, string])[] };

/** The map a JSON value holds; throws naming `path` and the entry that is not `[original, placeholder]`. */
export function parseScrubMap(raw: unknown, path: string): ScrubMap {
  const replace = typeof raw === "object" && raw !== null ? Reflect.get(raw, "replace") : undefined;
  if (!Array.isArray(replace)) {
    throw new Error(`${path}: must be {"replace": [[original, placeholder], …]}`);
  }
  const entries = replace.map((entry: unknown, n): readonly [string, string] => {
    if (
      Array.isArray(entry) &&
      entry.length === 2 &&
      typeof entry[0] === "string" &&
      entry[0] !== "" &&
      typeof entry[1] === "string"
    ) {
      return [entry[0], entry[1]];
    }
    throw new Error(`${path}: replace[${n}] must be [original, placeholder]`);
  });
  return { replace: entries };
}

/** Token shapes: deleted, never given a placeholder in their own shape. */
const TOKENS: readonly RegExp[] = [
  /\bgh[pousr]_[A-Za-z0-9]{20,}\b/gu,
  /\bgithub_pat_[A-Za-z0-9_]{20,}\b/gu,
  /\bsk-[A-Za-z0-9_-]{20,}\b/gu,
  /\bxox[abposr]-[A-Za-z0-9-]{10,}\b/gu,
  /\bovl_[a-z]_[A-Za-z0-9_-]{20,}\b/gu,
  /\bAKIA[0-9A-Z]{16}\b/gu,
  /\bBearer [A-Za-z0-9._~+/=-]{16,}/gu,
];
const EMAIL = /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/gu;
/** Not a person's address: the placeholder domain, or git's ssh user (`git@github.com`). */
const SAFE_EMAIL = /@example\.test$|^git@/u;
const HOME = /\/Users\/[A-Za-z0-9._-]+/gu;
const WORD_START = /^\w/u;
const WORD_END = /\w$/u;
const SPECIAL = /[.*+?^${}()|[\]\\]/gu;

type Rule = { readonly name: string; readonly pattern: RegExp; readonly to: string };

/** The map's entries as patterns, longest original first: `alice-dev/agent-skills` before `alice-dev`. */
function mapRules(map: ScrubMap): Rule[] {
  return [...map.replace]
    .map(([from, to], n) => ({ from, n, to }))
    .sort((a, b) => b.from.length - a.from.length)
    .map(({ from, n, to }) => {
      const body = from.replace(SPECIAL, "\\$&");
      const start = WORD_START.test(from) ? "\\b" : "";
      const end = WORD_END.test(from) ? "\\b" : "";
      return { name: `map#${n}`, pattern: new RegExp(`${start}${body}${end}`, "gu"), to };
    });
}

/** One run's state: the e-mail addresses already given a placeholder, so each keeps its own everywhere. */
export class Scrubber {
  private readonly rules: Rule[];
  private readonly emails = new Map<string, string>();

  constructor(map: ScrubMap) {
    this.rules = mapRules(map);
  }

  text(s: string): string {
    let out = s;
    for (const r of this.rules) {
      out = out.replace(r.pattern, () => r.to);
    }
    for (const t of TOKENS) {
      out = out.replace(t, "");
    }
    out = out.replace(EMAIL, (e) => (SAFE_EMAIL.test(e) ? e : this.email(e)));
    return out.replace(HOME, "/home/user");
  }

  private email(e: string): string {
    const known = this.emails.get(e);
    if (known !== undefined) {
      return known;
    }
    const fresh = `person-${this.emails.size + 1}@example.test`;
    this.emails.set(e, fresh);
    return fresh;
  }

  /** Every string leaf of a JSON value, keys and their order kept. */
  value(v: unknown): unknown {
    if (typeof v === "string") {
      return this.text(v);
    }
    if (Array.isArray(v)) {
      return v.map((x) => this.value(x));
    }
    if (v !== null && typeof v === "object") {
      return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, this.value(x)]));
    }
    return v;
  }
}

/** The indent a JSON file was written with: the leading spaces of its first indented line, else none. */
function indentOf(text: string): number {
  const line = text.split("\n").find((l) => l.startsWith(" "));
  return line === undefined ? 0 : line.length - line.trimStart().length;
}

/** `text` as JSON; throws `<path>[:<line>]: not JSON` when it is not. */
function parseJson(path: string, text: string, line?: number): unknown {
  try {
    return JSON.parse(text);
  } catch (cause) {
    throw new Error(`${path}${line === undefined ? "" : `:${line}`}: not JSON`, { cause });
  }
}

/** The scrubbed text of one file, by its kind; the input itself when nothing in it changed. */
export function scrubFile(path: string, text: string, s: Scrubber): string {
  if (path.endsWith(".jsonl")) {
    const out = text
      .split("\n")
      .map((line, n) =>
        line.trim() === "" ? line : JSON.stringify(s.value(parseJson(path, line, n + 1))),
      );
    const joined = out.join("\n");
    return sameValues(text, joined, true) ? text : joined;
  }
  if (path.endsWith(".json")) {
    const parsed = parseJson(path, text);
    const tail = text.endsWith("\n") ? "\n" : "";
    const out = JSON.stringify(s.value(parsed), null, indentOf(text)) + tail;
    return sameValues(text, out, false) ? text : out;
  }
  return s.text(text);
}

/** Whether two JSON or JSONL texts hold the same values: an unchanged file keeps its own bytes. */
function sameValues(a: string, b: string, lines: boolean): boolean {
  const norm = (t: string): string =>
    lines
      ? t
          .split("\n")
          .filter((l) => l.trim() !== "")
          .map((l) => JSON.stringify(JSON.parse(l)))
          .join("\n")
      : JSON.stringify(JSON.parse(t));
  return norm(a) === norm(b);
}

type Hit = { readonly file: string; readonly line: number; readonly kind: string };

/** Each line still matching a map original or a built-in class, named without the original. */
export function check(file: string, text: string, map: ScrubMap): Hit[] {
  const classes: Rule[] = [
    ...mapRules(map),
    ...TOKENS.map((pattern, n) => ({ name: `token#${n}`, pattern, to: "" })),
    { name: "home", pattern: HOME, to: "" },
  ];
  const hits: Hit[] = [];
  text.split("\n").forEach((line, i) => {
    for (const c of classes) {
      c.pattern.lastIndex = 0;
      if (c.pattern.test(line)) {
        hits.push({ file, kind: c.name, line: i + 1 });
      }
    }
    for (const e of line.match(EMAIL) ?? []) {
      if (!SAFE_EMAIL.test(e)) {
        hits.push({ file, kind: "email", line: i + 1 });
      }
    }
  });
  return hits;
}

type Options = {
  readonly mapPath: string;
  readonly explicit: boolean;
  readonly checkOnly: boolean;
  readonly files: readonly string[];
};

/** The run's options from its arguments and `$OVERLORD_EVAL_SCRUB_MAP`; the message when `--map` has no file. */
export function parseArgs(
  argv: readonly string[],
  mapVar: string | undefined,
): Options | { readonly error: string } {
  let mapPath = mapVar || join(homedir(), ".local/state/overlord/eval-scrub-map.json");
  let explicit = Boolean(mapVar);
  let checkOnly = false;
  const files: string[] = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i] ?? "";
    if (a === "--map") {
      const given = argv[++i];
      if (given === undefined) {
        return { error: "--map needs a file" };
      }
      mapPath = given;
      explicit = true;
    } else if (a === "--check") {
      checkOnly = true;
    } else {
      files.push(a);
    }
  }
  return { checkOnly, explicit, files, mapPath };
}

/** The map at `path`; a missing one is empty unless the run was told to use it (`explicit`). */
export async function loadMap(path: string, explicit: boolean): Promise<ScrubMap> {
  const file = Bun.file(path);
  if (!(await file.exists())) {
    if (explicit) {
      throw new Error(`${path}: no such map`);
    }
    return { replace: [] };
  }
  let raw: unknown;
  try {
    raw = await file.json();
  } catch (cause) {
    throw new Error(`${path}: not JSON`, { cause });
  }
  return parseScrubMap(raw, path);
}

/** Every hit of `check` over `files`, file by file in order. */
export async function checkFiles(files: readonly string[], map: ScrubMap): Promise<Hit[]> {
  const perFile = await Promise.all(
    files.map(async (f) => check(f, await Bun.file(f).text(), map)),
  );
  return perFile.flat();
}

/** The files whose scrubbed text differs from what they hold; throws on the first that cannot be scrubbed. */
export async function scrubFiles(
  files: readonly string[],
  map: ScrubMap,
): Promise<{ file: string; text: string }[]> {
  const s = new Scrubber(map);
  const rewrites: { file: string; text: string }[] = [];
  for (const f of files) {
    const before = await Bun.file(f).text();
    const after = scrubFile(f, before, s);
    if (after !== before) {
      rewrites.push({ file: f, text: after });
    }
  }
  return rewrites;
}

function message(e: unknown): string {
  return `eval-scrub: ${e instanceof Error ? e.message : String(e)}`;
}

async function main(argv: readonly string[]): Promise<number> {
  const opts = parseArgs(argv, process.env["OVERLORD_EVAL_SCRUB_MAP"]);
  if ("error" in opts) {
    console.error(`eval-scrub: ${opts.error}`);
    return 2;
  }
  let map: ScrubMap;
  try {
    map = await loadMap(opts.mapPath, opts.explicit);
  } catch (e) {
    console.error(message(e));
    return 2;
  }
  if (map.replace.length === 0) {
    console.error(`eval-scrub: no map at ${opts.mapPath}: built-in classes only`);
  }
  if (opts.checkOnly) {
    const hits = await checkFiles(opts.files, map);
    for (const h of hits) {
      console.log(`${h.file}:${h.line}: ${h.kind}`);
    }
    console.log(`eval-scrub --check: ${hits.length} hit(s) in ${opts.files.length} file(s)`);
    return hits.length === 0 ? 0 : 1;
  }
  let rewrites: { file: string; text: string }[];
  try {
    rewrites = await scrubFiles(opts.files, map);
  } catch (e) {
    console.error(message(e));
    return 2;
  }
  for (const r of rewrites) {
    await Bun.write(r.file, r.text);
  }
  console.log(`eval-scrub: ${rewrites.length} of ${opts.files.length} file(s) rewritten`);
  return 0;
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2)));
}
