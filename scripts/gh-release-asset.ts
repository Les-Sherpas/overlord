/**
 * `bun scripts/gh-release-asset.ts --repo <owner/name> --tag <vX.Y.Z> --file <absolute path> --token-file <file>`:
 * attaches <file> to the GitHub release of <tag>, under its base name, with the token in <token-file> (deleted once
 * read, as ci-token.sh does). An asset is never replaced: a release that already carries one of that name is refused
 * before anything is uploaded.
 *
 * A release workflow's attach step runs it after a build ran third-party code in the workspace, so it runs from a copy
 * checked against the sha256 the step pins, with nothing else in its environment, from a temporary directory (AGENTS.md
 * "CI"); gh-release-asset.test.ts holds every pipeline to that. Exit 2: a refused call; exit 1: GitHub refused, or the
 * asset is already there.
 */
import { readFile, unlink } from "node:fs/promises";
import { basename, isAbsolute } from "node:path";
import process from "node:process";

/** A call the script refuses before it talks to GitHub. */
export class UsageError extends Error {}
/** GitHub refused, or answered with something other than what was asked. */
export class UploadError extends Error {}

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

export type UploadRequest = {
  readonly repo: string;
  readonly tag: string;
  readonly file: string;
  readonly tokenFile: string;
};

const USAGE =
  "usage: gh-release-asset.ts --repo <owner/name> --tag <vX.Y.Z> --file <absolute path> --token-file <file>";
const REPO = /^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/u;
const TAG = /^v[0-9]+\.[0-9]+\.[0-9]+$/u;

/** The upload `argv` asks for; throws a UsageError naming the first problem. */
export function parseUpload(argv: readonly string[]): UploadRequest {
  const values = new Map<string, string>();
  for (let index = 0; index < argv.length; index += 2) {
    const flag = argv[index] ?? "";
    const value = argv[index + 1];
    if (!["--repo", "--tag", "--file", "--token-file"].includes(flag) || value === undefined) {
      throw new UsageError(`unexpected ${JSON.stringify(flag)}: ${USAGE}`);
    }
    if (values.has(flag)) {
      throw new UsageError(`${flag} given twice: ${USAGE}`);
    }
    values.set(flag, value);
  }
  const repo = values.get("--repo") ?? "";
  const tag = values.get("--tag") ?? "";
  const file = values.get("--file") ?? "";
  const tokenFile = values.get("--token-file") ?? "";
  if (!REPO.test(repo)) {
    throw new UsageError(`--repo ${JSON.stringify(repo)} is not owner/name: ${USAGE}`);
  }
  if (!TAG.test(tag)) {
    throw new UsageError(`--tag ${JSON.stringify(tag)} is not vX.Y.Z: ${USAGE}`);
  }
  // The step runs from a temporary directory, never the workspace: a relative path would name nothing there.
  if (!isAbsolute(file)) {
    throw new UsageError(`--file ${JSON.stringify(file)} is not an absolute path: ${USAGE}`);
  }
  if (tokenFile === "") {
    throw new UsageError(`--token-file is missing: ${USAGE}`);
  }
  return { file, repo, tag, tokenFile };
}

function field(value: unknown, name: string): unknown {
  return typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined;
}

async function json(response: Response, what: string): Promise<unknown> {
  const text = await response.text();
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (cause) {
    throw new UploadError(`GitHub answered ${what} with ${response.status} and no JSON`, {
      cause,
    });
  }
  if (!response.ok) {
    throw new UploadError(
      `GitHub answered ${what} with ${response.status}: ${String(field(parsed, "message"))}`,
    );
  }
  return parsed;
}

export type Asset = {
  readonly repo: string;
  readonly tag: string;
  readonly name: string;
  readonly bytes: Uint8Array;
  readonly token: string;
};

/** Uploads `bytes` as `name` to the release of `tag`; returns the asset's download URL. */
export async function upload(
  { repo, tag, name, bytes, token }: Asset,
  fetchFn: Fetch,
): Promise<string> {
  const github = {
    Accept: "application/vnd.github+json",
    Authorization: `Bearer ${token}`,
    "X-GitHub-Api-Version": "2022-11-28",
  };
  const lookup = `GET /repos/${repo}/releases/tags/${tag}`;
  const release = await json(
    await fetchFn(`https://api.github.com/repos/${repo}/releases/tags/${tag}`, {
      headers: github,
      method: "GET",
    }),
    lookup,
  );
  const id = field(release, "id");
  const assets = field(release, "assets");
  if (typeof id !== "number" || !Array.isArray(assets)) {
    throw new UploadError(`${lookup} answered no release id and asset list`);
  }
  if (assets.some((existing) => field(existing, "name") === name)) {
    throw new UploadError(`${tag} already carries ${name}: an asset is never replaced`);
  }
  const post = `POST /repos/${repo}/releases/${id}/assets?name=${name}`;
  const stored = await json(
    await fetchFn(
      `https://uploads.github.com/repos/${repo}/releases/${id}/assets?name=${encodeURIComponent(name)}`,
      {
        body: bytes,
        headers: { ...github, "Content-Type": "application/octet-stream" },
        method: "POST",
      },
    ),
    post,
  );
  const url = field(stored, "browser_download_url");
  if (
    field(stored, "name") !== name ||
    field(stored, "size") !== bytes.byteLength ||
    typeof url !== "string"
  ) {
    throw new UploadError(
      `${post} answered an asset named ${String(field(stored, "name"))} of ${String(field(stored, "size"))} bytes, not ${name} of ${bytes.byteLength}`,
    );
  }
  return url;
}

export async function main(argv: readonly string[], fetchFn: Fetch): Promise<number> {
  try {
    const request = parseUpload(argv);
    const token = (await readFile(request.tokenFile, "utf8")).trim();
    await unlink(request.tokenFile);
    if (token === "") {
      throw new UploadError(`${request.tokenFile} holds no token: the workflow's mint step`);
    }
    const name = basename(request.file);
    const bytes = await readFile(request.file);
    const url = await upload({ ...request, bytes, name, token }, fetchFn);
    process.stdout.write(`${request.tag}: attached ${name}, ${url}\n`);
    return 0;
  } catch (error) {
    if (error instanceof UsageError) {
      process.stderr.write(`gh-release-asset.ts: ${error.message}\n`);
      return 2;
    }
    if (error instanceof UploadError) {
      process.stderr.write(`gh-release-asset.ts: ${error.message}\n`);
      return 1;
    }
    throw error;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), fetch));
}
