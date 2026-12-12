// The coverage tables `just coverage`, `just test` and `just web-gate` print, and the floor they hold each side to.
//
//   bun scripts/coverage-table.ts rust <lcov> <llvm-cov json export> <min lines %> [--save <file>]   per crate, then per overlord module
//   bun scripts/coverage-table.ts web <vitest coverage-summary.json> <min lines %> [--save <file>]   per web/src directory
//   bun scripts/coverage-table.ts extension <bun lcov.info> <min lines %> [--save <file>]          per extension/ file
//   bun scripts/coverage-table.ts combined <min lines %> <saved file>...                          every side, then all lines together
//
// Exit 1 when the total's line coverage is below the floor, after printing the table and the verdict. `--save` writes
// the side's line counter (`{"side", "covered", "count"}`) for `combined`, which sums the sides' lines.
//
// Rust counts product code only. cargo-llvm-cov already leaves out `tests/` directories (the in-crate `src/tests/`);
// an inline `#[cfg(test)] mod tests` sits in the product file, so its functions are found by their mangled path (a
// `tests` module) in the JSON export and their line spans dropped from the lcov lines.
import { readFileSync, writeFileSync } from "node:fs";
import process from "node:process";

const TESTS_MODULE = /(?<![0-9])5tests/u;
const LCOV_SOURCE_FILE = /^SF:(?<path>.*)$/mu;
const LCOV_FUNCTION_HITS = /^FNDA:(?<hits>\d+),(?<name>.*)$/gmu;
const LCOV_FUNCTION = /^FN:(?<line>\d+),(?<name>.*)$/gmu;
const LCOV_LINE = /^DA:(?<line>\d+),(?<hits>\d+)/gmu;
const LCOV_LINES_FOUND = /^LF:(?<count>\d+)$/mu;
const LCOV_LINES_HIT = /^LH:(?<covered>\d+)$/mu;
const RUST_SOURCE = /crates\/(?<crate>[^/]+)\/src\/(?<module>[^/]+)/u;
const RUST_EXTENSION = /\.rs$/u;

/** A named group of a regex match, "" when it did not take part. */
function group(match: RegExpMatchArray, key: string): string {
  return match.groups?.[key] ?? "";
}

/** One counter of an llvm-cov file summary. */
interface Counter {
  count: number;
  covered: number;
}

/** One product file's counters, test code left out. */
export interface RustFile {
  filename: string;
  summary: Tally;
}

/** Covered and total of lines and functions for one table row. */
export interface Tally {
  functions: Counter;
  lines: Counter;
}

/** A function of `cargo llvm-cov report --json`: its mangled name, files, and regions `[line, col, endLine, endCol, count, fileId, ...]`. */
export interface ExportedFunction {
  filenames: string[];
  name: string;
  regions: number[][];
}

/** Whether a mangled function belongs to a `tests` module (`#[cfg(test)] mod tests`): its path holds the identifier `tests`. */
export function isTestFunction(mangled: string): boolean {
  return TESTS_MODULE.test(mangled);
}

/** The line span of a test function in its own file (region file id 0), or null when it has none. */
function spanOf(fn: ExportedFunction): [number, number] | null {
  const lines = fn.regions.filter((r) => r[5] === 0).flatMap((r) => [r[0] ?? 0, r[2] ?? 0]);
  return lines.length === 0 ? null : [Math.min(...lines), Math.max(...lines)];
}

/** Per file, the line spans of its test functions, from the regions each function has in its own file. */
export function testSpans(functions: readonly ExportedFunction[]): Map<string, [number, number][]> {
  const spans = new Map<string, [number, number][]>();
  for (const fn of functions.filter((f) => isTestFunction(f.name))) {
    const [file] = fn.filenames;
    const span = spanOf(fn);
    if (file !== undefined && span !== null) {
      spans.set(file, [...(spans.get(file) ?? []), span]);
    }
  }
  return spans;
}

/** One lcov record's function counters, test functions left out. */
function functionTally(record: string): Counter {
  const hits = new Map<string, number>();
  for (const found of record.matchAll(LCOV_FUNCTION_HITS)) {
    hits.set(group(found, "name"), Number(group(found, "hits")));
  }
  const names = [...record.matchAll(LCOV_FUNCTION)]
    .map((found) => group(found, "name"))
    .filter((name) => !isTestFunction(name));
  return { count: names.length, covered: names.filter((name) => (hits.get(name) ?? 0) > 0).length };
}

/** One lcov record's line counters, the lines inside the `spans` of test functions left out. */
function lineTally(record: string, spans: readonly [number, number][]): Counter {
  const lines = [...record.matchAll(LCOV_LINE)]
    .map((found) => ({ line: Number(group(found, "line")), hits: Number(group(found, "hits")) }))
    .filter(({ line }) => !spans.some(([from, to]) => line >= from && line <= to));
  return { count: lines.length, covered: lines.filter(({ hits }) => hits > 0).length };
}

/** The product files of an lcov report: each file's DA lines and FN functions, minus those inside `spans`. */
export function productFiles(lcov: string, spans: Map<string, [number, number][]>): RustFile[] {
  const files: RustFile[] = [];
  for (const record of lcov.split("end_of_record")) {
    const source = LCOV_SOURCE_FILE.exec(record);
    const filename = source === null ? undefined : group(source, "path");
    if (filename !== undefined) {
      files.push({
        filename,
        summary: {
          functions: functionTally(record),
          lines: lineTally(record, spans.get(filename) ?? []),
        },
      });
    }
  }
  return files;
}

/** A named row of a table. */
export interface Row {
  name: string;
  tally: Tally;
}

function emptyTally(): Tally {
  return { functions: { count: 0, covered: 0 }, lines: { count: 0, covered: 0 } };
}

function add(into: Tally, summary: Tally): void {
  for (const kind of ["functions", "lines"] as const) {
    into[kind].count += summary[kind].count;
    into[kind].covered += summary[kind].covered;
  }
}

function tallyOf(map: Map<string, Tally>, name: string): Tally {
  const found = map.get(name) ?? emptyTally();
  map.set(name, found);
  return found;
}

/** `covered / count` as a percentage with one decimal; a counter with nothing to cover reads 100. */
export function percent(counter: Counter): number {
  return counter.count === 0 ? 100 : Math.round((counter.covered / counter.count) * 1000) / 10;
}

/**
 * The crate of a workspace file (`crates/<crate>/src/...`), and for the overlord crate the module (`overlord/<module>`),
 * its source files at the root of `src/` each their own module named after the file.
 */
export function unitOfRustFile(path: string): string | null {
  const found = RUST_SOURCE.exec(path);
  if (found === null) {
    return null;
  }
  const crate = group(found, "crate");
  const module = group(found, "module").replace(RUST_EXTENSION, "");
  return crate === "overlord" ? `overlord/${module}` : crate;
}

/** The rows of an llvm-cov summary: the crates, and the overlord crate's modules, plus the workspace total. */
export function rustRows(files: readonly RustFile[]): {
  crates: Row[];
  modules: Row[];
  total: Tally;
} {
  const crates = new Map<string, Tally>();
  const modules = new Map<string, Tally>();
  const total = emptyTally();
  for (const file of files) {
    const unit = unitOfRustFile(file.filename);
    if (unit !== null) {
      const crate = unit.startsWith("overlord/") ? "overlord" : unit;
      add(tallyOf(crates, crate), file.summary);
      if (crate === "overlord") {
        add(tallyOf(modules, unit), file.summary);
      }
      add(total, file.summary);
    }
  }
  function rows(map: Map<string, Tally>): Row[] {
    return [...map]
      .map(([name, tally]) => ({ name, tally }))
      .sort((a, b) => b.tally.lines.count - a.tally.lines.count);
  }
  return { crates: rows(crates), modules: rows(modules), total };
}

const PACKAGE_SOURCE = /\/packages\/(?<pkg>[^/]+)\/src\/(?<rest>.+)$/u;

/**
 * The directory of a `web/src` file: `src/features/<feature>`, else `src/<directory>`, else the file itself. A file of
 * `packages/<pkg>/src` is `packages/<pkg>/<directory>`, so `@overlord/core`'s chat is its own row beside the web's.
 */
export function webUnitOf(path: string): string {
  const packaged = PACKAGE_SOURCE.exec(path);
  if (packaged !== null) {
    const rest = group(packaged, "rest").split("/");
    const [first = ""] = rest;
    return `packages/${group(packaged, "pkg")}/${rest.length > 1 ? first : rest.join("/")}`;
  }
  const parts = path.slice(path.indexOf("/src/") + 1).split("/");
  if (parts[1] === "features" && parts.length > 3) {
    return parts.slice(0, 3).join("/");
  }
  return parts.length > 2 ? parts.slice(0, 2).join("/") : parts.join("/");
}

/** The rows of a vitest json-summary (lines only) and its total. */
export function webRows(summary: Record<string, { lines: { covered: number; total: number } }>): {
  rows: Row[];
  total: Tally;
} {
  const byDirectory = new Map<string, Tally>();
  const total = emptyTally();
  for (const [path, entry] of Object.entries(summary).filter(([name]) => name !== "total")) {
    const counter = { count: entry.lines.total, covered: entry.lines.covered };
    const tally: Tally = { ...emptyTally(), lines: counter };
    add(tallyOf(byDirectory, webUnitOf(path)), tally);
    add(total, tally);
  }
  const rows = [...byDirectory]
    .filter(([, tally]) => tally.lines.count > 0)
    .map(([name, tally]) => ({ name, tally }))
    .sort((a, b) => b.tally.lines.count - a.tally.lines.count);
  return { rows, total };
}

/** A table: one line per row, lines (covered/total, %), and functions when `wide`. */
export function render(title: string, rows: readonly Row[], total: Row, wide: boolean): string {
  const width = Math.max(...[...rows, total].map((row) => row.name.length), title.length);
  const header = wide ? "lines            functions" : "lines";
  function cell(counter: Counter): string {
    return `${percent(counter).toFixed(1).padStart(5)}%`;
  }
  function line(row: Row): string {
    const missed = String(row.tally.lines.count - row.tally.lines.covered).padStart(6);
    return `${row.name.padEnd(width)}  ${cell(row.tally.lines)} ${missed} missed${wide ? `  ${cell(row.tally.functions)}` : ""}`;
  }
  return [
    `${title.padEnd(width)}  ${header}`,
    ...rows.map(line),
    "-".repeat(width + 30),
    line(total),
  ].join("\n");
}

/** The line counter of each file of an lcov report (bun's): `LF`/`LH` per `SF` record, test files left out. */
export function lcovRows(lcov: string): { rows: Row[]; total: Tally } {
  const total = emptyTally();
  const rows: Row[] = [];
  for (const record of lcov.split("end_of_record")) {
    const source = record.match(LCOV_SOURCE_FILE);
    if (!source) continue;
    const name = group(source, "path");
    if (/\.test\.tsx?$/u.test(name)) continue;
    const found = record.match(LCOV_LINES_FOUND);
    const hit = record.match(LCOV_LINES_HIT);
    const tally: Tally = {
      ...emptyTally(),
      lines: {
        count: Number(found ? group(found, "count") : 0),
        covered: Number(hit ? group(hit, "covered") : 0),
      },
    };
    add(total, tally);
    if (tally.lines.count > 0) rows.push({ name, tally });
  }
  rows.sort((a, b) => b.tally.lines.count - a.tally.lines.count);
  return { rows, total };
}

/** One side's saved line counter, for `combined`. */
export interface Saved {
  side: string;
  covered: number;
  count: number;
}

/** Every side's lines, then all of them together: the rows and the total `combined` prints. */
export function combinedRows(sides: readonly Saved[]): { rows: Row[]; total: Tally } {
  const total = emptyTally();
  const rows = sides.map((side) => {
    const tally: Tally = { ...emptyTally(), lines: { count: side.count, covered: side.covered } };
    add(total, tally);
    return { name: side.side, tally };
  });
  return { rows, total };
}

const USAGE =
  "usage: coverage-table.ts rust <lcov> <llvm-cov json> <min %> [--save <file>] | web <coverage-summary.json> <min %> [--save <file>] | extension <lcov.info> <min %> [--save <file>] | combined <min %> <saved file>...\n";

/** The side's table and its total, from its report files; null when the arguments do not fit `kind`. */
function sideTable(
  kind: string,
  inputs: readonly string[],
): { table: string; total: Tally } | null {
  if (kind === "rust" && inputs.length === 2) {
    const [lcovPath = "", exportPath = ""] = inputs;
    const exported = JSON.parse(readFileSync(exportPath, "utf8")) as {
      data: { functions: ExportedFunction[] }[];
    };
    const files = productFiles(
      readFileSync(lcovPath, "utf8"),
      testSpans(exported.data[0]?.functions ?? []),
    );
    const rust = rustRows(files);
    const crates = render(
      "crate",
      rust.crates,
      { name: "rust workspace", tally: rust.total },
      true,
    );
    const overlord = rust.crates.find((r) => r.name === "overlord")?.tally ?? emptyTally();
    const modules = render(
      "overlord module",
      rust.modules,
      { name: "overlord crate", tally: overlord },
      true,
    );
    return { table: `${crates}\n\n${modules}`, total: rust.total };
  }
  if (kind === "web" && inputs.length === 1) {
    const summary = JSON.parse(readFileSync(inputs[0] ?? "", "utf8")) as Record<
      string,
      { lines: { covered: number; total: number } }
    >;
    const web = webRows(summary);
    return {
      table: render("web/src directory", web.rows, { name: "web/src", tally: web.total }, false),
      total: web.total,
    };
  }
  if (kind === "extension" && inputs.length === 1) {
    const extension = lcovRows(readFileSync(inputs[0] ?? "", "utf8"));
    return {
      table: render(
        "extension file",
        extension.rows,
        { name: "extension", tally: extension.total },
        false,
      ),
      total: extension.total,
    };
  }
  return null;
}

function verdict(kind: string, total: Tally, min: number): boolean {
  const lines = percent(total.lines);
  const ok = lines >= min;
  process.stdout.write(
    `\n${kind} line coverage ${lines.toFixed(1)}% (${total.lines.covered}/${total.lines.count}), floor ${min}%: ${ok ? "ok" : "BELOW THE FLOOR"}\n`,
  );
  return ok;
}

function main(argv: readonly string[]): number {
  const [kind = "", ...rest] = argv;
  if (kind === "combined") {
    const [floor, ...saved] = rest;
    const min = Number(floor);
    if (!Number.isFinite(min) || saved.length === 0) {
      process.stderr.write(USAGE);
      return 2;
    }
    const combined = combinedRows(
      saved.map((path) => JSON.parse(readFileSync(path, "utf8")) as Saved),
    );
    process.stdout.write(
      `${render("side", combined.rows, { name: "combined", tally: combined.total }, false)}\n`,
    );
    return verdict("combined", combined.total, min) ? 0 : 1;
  }
  const at = rest.indexOf("--save");
  const savePath = at === -1 ? undefined : rest[at + 1];
  const args = at === -1 ? rest : rest.slice(0, at);
  const min = Number(args.at(-1));
  const side = Number.isFinite(min) ? sideTable(kind, args.slice(0, -1)) : null;
  if (side === null || (at !== -1 && savePath === undefined)) {
    process.stderr.write(USAGE);
    return 2;
  }
  process.stdout.write(`${side.table}\n`);
  if (savePath !== undefined) {
    const saved: Saved = {
      side: kind,
      covered: side.total.lines.covered,
      count: side.total.lines.count,
    };
    writeFileSync(savePath, `${JSON.stringify(saved)}\n`);
  }
  return verdict(kind, side.total, min) ? 0 : 1;
}

if (import.meta.main) {
  process.exit(main(process.argv.slice(2)));
}
