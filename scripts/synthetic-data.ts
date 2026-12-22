/**
 * `bun scripts/synthetic-data.ts <diff-file|->`: the gate that keeps real data out of the tree (AGENTS.md "Test data,
 * screenshots and fixtures are synthetic"). It reads `git diff --name-status --no-renames -z <merge-base> HEAD` (a file,
 * or stdin for `-`) run from the repository root, and fails when the pull request adds or changes a subject (an image,
 * a video, an audio file, a PDF, a file under a fixtures/testdata/seeds directory, a file named `*fixture*`, a `.jsonl`,
 * `.har` or `.eml` capture) outside SYNTHETIC_ALLOWLIST that has no marker.
 *
 * The marker is a sidecar next to the file, `<file>.synthetic`, holding at least one non-blank line that says how the
 * data was made. Per file, so every capture a pull request adds shows its own marker in the diff; beside the file, so it
 * moves and is deleted with it. Changing or removing a marker rechecks its subject; a sidecar left behind by a deleted
 * or renamed file also fails.
 */
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";

export const SIDECAR_SUFFIX = ".synthetic";

/** Path prefixes whose files are product assets drawn by hand (icons, logos), never captures: no marker needed. */
export const SYNTHETIC_ALLOWLIST: readonly string[] = ["web/public/", "web/src/assets/"];

const MEDIA_EXTENSIONS: ReadonlySet<string> = new Set(
  [
    ...[
      "png",
      "jpg",
      "jpeg",
      "gif",
      "webp",
      "avif",
      "bmp",
      "tif",
      "tiff",
      "heic",
      "heif",
      "ico",
      "svg",
    ],
    ...["mp4", "mov", "webm", "mkv", "avi", "wav", "mp3", "m4a", "ogg", "flac", "pdf"],
  ].map((ext) => `.${ext}`),
);
const CAPTURE_EXTENSIONS: ReadonlySet<string> = new Set([".jsonl", ".har", ".eml"]);
const FIXTURE_DIRECTORIES: ReadonlySet<string> = new Set([
  "fixture",
  "fixtures",
  "__fixtures__",
  "testdata",
  "seed",
  "seeds",
]);

export type DiffEntry = { readonly status: "changed" | "deleted"; readonly path: string };

/** What the check reads of the pull request's head tree, rooted at the repository. */
export type HeadTree = {
  readonly exists: (path: string) => boolean;
  readonly readText: (path: string) => string | null;
};

export class DiffParseError extends Error {}

const extensionOf = (name: string): string => {
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? "" : name.slice(dot).toLowerCase();
};

/** Whether `path` (repository-relative, `/`-separated) is an image or fixture that must carry a marker. */
export function needsSyntheticMarker(path: string): boolean {
  if (path.endsWith(SIDECAR_SUFFIX) || SYNTHETIC_ALLOWLIST.some((p) => path.startsWith(p))) {
    return false;
  }
  const segments = path.split("/");
  const name = segments.at(-1) ?? "";
  const ext = extensionOf(name);
  return (
    MEDIA_EXTENSIONS.has(ext) ||
    CAPTURE_EXTENSIONS.has(ext) ||
    name.toLowerCase().includes("fixture") ||
    segments.slice(0, -1).some((dir) => FIXTURE_DIRECTORIES.has(dir.toLowerCase()))
  );
}

/** Parses `git diff --name-status --no-renames -z`: `<status>\0<path>\0` pairs; A, M and T change a file, D deletes it. */
export function parseNameStatus(raw: string): DiffEntry[] {
  const fields = raw.split("\0");
  if (fields.at(-1) === "") {
    fields.pop();
  }
  if (fields.length % 2 !== 0) {
    throw new DiffParseError(
      `the diff has ${fields.length} NUL-separated fields, expected <status> <path> pairs: run git diff with --name-status --no-renames -z`,
    );
  }
  const entries: DiffEntry[] = [];
  for (let i = 0; i < fields.length; i += 2) {
    const status = fields[i] ?? "";
    const path = fields[i + 1] ?? "";
    if (status === "A" || status === "M" || status === "T") {
      entries.push({ path, status: "changed" });
    } else if (status === "D") {
      entries.push({ path, status: "deleted" });
    } else {
      throw new DiffParseError(
        `status "${status}" for ${path}: expected A, M, T or D; run git diff with --no-renames on a merged tree`,
      );
    }
  }
  return entries;
}

/** `text` as one POSIX shell word: single-quoted, any `'` inside closed, escaped and reopened. */
function shellWord(text: string): string {
  return `'${text.replaceAll("'", `'\\''`)}'`;
}

/**
 * The command that writes `sidecar`, to run only once the subject is confirmed synthetic: the marker is an attestation,
 * so the gate prints it and never writes it, and its placeholder must be replaced by how the data was made.
 */
export function markerCommand(sidecar: string): string {
  return `printf '%s\\n' ${shellWord(MARKER_PLACEHOLDER)} > ${shellWord(sidecar)}`;
}

/** The text markerCommand prints for the author to replace; a marker still holding it attests nothing. */
export const MARKER_PLACEHOLDER = "<how it was made: generator, seed, invented names>";

function markerProblem(
  { path, status }: DiffEntry,
  tree: HeadTree,
  checked: Set<string>,
): string | undefined {
  const isMarker = path.endsWith(SIDECAR_SUFFIX);
  const subject = isMarker ? path.slice(0, -SIDECAR_SUFFIX.length) : path;
  const sidecar = isMarker ? path : path + SIDECAR_SUFFIX;
  if (isMarker && !tree.exists(subject)) {
    return status === "changed"
      ? `${sidecar}: marks ${subject}, which is not in the tree; delete the marker or move it with its file`
      : undefined;
  }
  if (!isMarker && status === "deleted") {
    return tree.exists(sidecar)
      ? `${sidecar}: ${subject} was deleted; delete its marker too`
      : undefined;
  }
  if (checked.has(subject) || !needsSyntheticMarker(subject)) {
    return undefined;
  }
  checked.add(subject);
  const marker = tree.readText(sidecar);
  if (marker === null) {
    return `${subject}: an image or fixture without ${sidecar}; replace real data with synthetic data, then, once you confirmed it is synthetic, add the marker saying how it was made: ${markerCommand(sidecar)}`;
  }
  if (marker.trim() === "" || marker.includes(MARKER_PLACEHOLDER)) {
    return `${sidecar}: empty or still the placeholder; write how ${subject} was made (seed, generator, invented names)`;
  }
  return undefined;
}

/** One line per problem, each naming the file and the fix; empty when the pull request passes. */
export function syntheticMarkerProblems(entries: readonly DiffEntry[], tree: HeadTree): string[] {
  const problems: string[] = [];
  const checked = new Set<string>();
  for (const entry of entries) {
    const problem = markerProblem(entry, tree, checked);
    if (problem !== undefined) {
      problems.push(problem);
    }
  }
  return problems;
}

export function diskTree(root: string): HeadTree {
  return {
    exists: (path) => existsSync(join(root, path)),
    readText: (path) => {
      const file = join(root, path);
      return existsSync(file) ? readFileSync(file, "utf8") : null;
    },
  };
}

export function main(argv: readonly string[], root: string, readStdin: () => string): number {
  const source = argv[0];
  if (argv.length !== 1 || source === undefined) {
    console.error(
      "usage: bun scripts/synthetic-data.ts <diff-file|->  (git diff --name-status --no-renames -z)",
    );
    return 2;
  }
  const entries = parseNameStatus(source === "-" ? readStdin() : readFileSync(source, "utf8"));
  const problems = syntheticMarkerProblems(entries, diskTree(root));
  for (const problem of problems) {
    console.error(problem);
  }
  if (problems.length > 0) {
    console.error(
      `${problems.length} file(s) fail the synthetic-data gate: AGENTS.md "Test data, screenshots and fixtures are synthetic"`,
    );
    return 1;
  }
  console.log(
    `synthetic-data: ${entries.length} changed file(s) checked, every image and fixture marked`,
  );
  return 0;
}

if (import.meta.main) {
  process.exit(main(process.argv.slice(2), process.cwd(), () => readFileSync(0, "utf8")));
}
