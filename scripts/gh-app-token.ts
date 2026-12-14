/**
 * `bun scripts/gh-app-token.ts --repo <owner/name>... --permission <name>=<read|write>... --out <file>`: mints a 1 h
 * installation token of the GitHub App les-sherpas-woodpecker-ci, limited to the named repositories (one owner) and to
 * the named permissions, and writes it to <file> (mode 0600, never an existing file). GitHub would otherwise grant every
 * permission the App holds on every repository it is installed on, so a call without a repository or a permission is
 * refused, and so is a write permission on a pull request event. GH_APP_ID and GH_APP_PEM come from the repository
 * secrets gh_app_id and gh_app_pem; CI_PIPELINE_EVENT is the workflow event.s name.
 *
 * Only a workflow's mint step runs it, from a copy checked against the sha256 the step pins, with nothing else in its
 * environment (AGENTS.md "CI"); gh-app-token.test.ts holds every pipeline to that. Exit 2: a refused call; exit 1:
 * GitHub refused or granted something else, and nothing is written.
 */
import { createSign } from "node:crypto";
import { mkdir, writeFile } from "node:fs/promises";
import { dirname } from "node:path";
import process from "node:process";

export type Level = "read" | "write";

export type TokenRequest = {
  readonly owner: string;
  /** Repository names under `owner`, as GitHub's `repositories` field takes them. */
  readonly repositories: readonly string[];
  readonly permissions: Readonly<Record<string, Level>>;
  readonly out: string;
};

/** A call the script refuses before it talks to GitHub. */
export class UsageError extends Error {}
/** GitHub refused, or answered with something other than what was asked. */
export class MintError extends Error {}

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

const USAGE =
  "usage: gh-app-token.ts --repo <owner/name>... --permission <name>=<read|write>... --out <file>";
const REPO = /^([A-Za-z0-9-]+)\/([A-Za-z0-9._-]+)$/u;
const PERMISSION = /^([a-z_]+)=(read|write)$/u;
const PULL_REQUEST_EVENTS: Readonly<Record<string, true>> = {
  pull_request: true,
  pull_request_closed: true,
  pull_request_metadata: true,
};
// GitHub adds metadata:read to every installation token, asked or not.
const IMPLIED = { metadata: "read" } as const;

/** The token `argv` asks for, on a pipeline of `event`; throws a UsageError naming the first problem. */
export function parseRequest(argv: readonly string[], event: string | undefined): TokenRequest {
  const repos: string[] = [];
  const permissions: Record<string, Level> = {};
  let out: string | undefined;
  for (let i = 0; i < argv.length; i += 2) {
    const flag = argv[i];
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new UsageError(`${flag} needs a value\n${USAGE}`);
    }
    if (flag === "--repo") {
      if (!REPO.test(value)) {
        throw new UsageError(`--repo ${value} is not <owner/name>`);
      }
      if (repos.includes(value)) {
        throw new UsageError(`--repo ${value} is named twice`);
      }
      repos.push(value);
    } else if (flag === "--permission") {
      const match = PERMISSION.exec(value);
      if (match?.[1] === undefined) {
        throw new UsageError(
          `--permission ${value} is not <name>=<read|write> (admin is never minted)`,
        );
      }
      if (match[1] in permissions) {
        throw new UsageError(`--permission ${match[1]} is named twice`);
      }
      permissions[match[1]] = match[2] === "write" ? "write" : "read";
    } else if (flag === "--out") {
      out = value;
    } else {
      throw new UsageError(`unknown argument ${flag}\n${USAGE}`);
    }
  }
  const first = repos[0];
  if (first === undefined) {
    throw new UsageError(
      `name at least one --repo: a token without one reaches every repository the App is on\n${USAGE}`,
    );
  }
  if (Object.keys(permissions).length === 0) {
    throw new UsageError(
      `name at least one --permission: a token without one holds every permission the App has\n${USAGE}`,
    );
  }
  if (out === undefined) {
    throw new UsageError(`name the --out file the token is written to\n${USAGE}`);
  }
  const owner = first.slice(0, first.indexOf("/"));
  const foreign = repos.find((repo) => !repo.startsWith(`${owner}/`));
  if (foreign !== undefined) {
    throw new UsageError(`--repo ${foreign} is not under ${owner}: one token covers one owner`);
  }
  const written = Object.keys(permissions).filter((name) => permissions[name] === "write");
  if (event !== undefined && PULL_REQUEST_EVENTS[event] === true && written.length > 0) {
    throw new UsageError(
      `a ${event} pipeline gets read-only tokens: ${written.join(", ")}=write is refused`,
    );
  }
  return {
    owner,
    out,
    permissions,
    repositories: repos.map((repo) => repo.slice(owner.length + 1)),
  };
}

/** The App's 10-minute JWT (RS256), backdated a minute for clock drift, as GitHub's App authentication asks. */
export function appJwt(appId: string, pem: string, nowSeconds: number): string {
  const unsigned = [
    { alg: "RS256", typ: "JWT" },
    { exp: nowSeconds + 540, iat: nowSeconds - 60, iss: appId },
  ]
    .map((part) => Buffer.from(JSON.stringify(part)).toString("base64url"))
    .join(".");
  let signature: string;
  try {
    signature = createSign("RSA-SHA256").update(unsigned).sign(pem, "base64url");
  } catch (cause) {
    throw new MintError(`GH_APP_PEM is no usable RSA private key (${(cause as Error).message})`, {
      cause,
    });
  }
  return `${unsigned}.${signature}`;
}

type GithubCall = {
  readonly method: "GET" | "POST";
  readonly path: string;
  readonly body?: object;
};

async function github(fetchFn: Fetch, jwt: string, { method, path, body }: GithubCall) {
  const response = await fetchFn(`https://api.github.com${path}`, {
    body: body === undefined ? null : JSON.stringify(body),
    headers: {
      Accept: "application/vnd.github+json",
      Authorization: `Bearer ${jwt}`,
      "Content-Type": "application/json",
      "X-GitHub-Api-Version": "2022-11-28",
    },
    method,
  });
  const text = await response.text();
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (cause) {
    throw new MintError(`GitHub answered ${method} ${path} with ${response.status} and no JSON`, {
      cause,
    });
  }
  if (!response.ok) {
    const message = field(parsed, "message");
    throw new MintError(
      `GitHub answered ${method} ${path} with ${response.status}: ${String(message)}`,
    );
  }
  return parsed;
}

type Granted = { readonly token: string; readonly expiresAt: string };

function field(value: unknown, name: string): unknown {
  return typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined;
}

function sameEntries(
  a: Readonly<Record<string, unknown>>,
  b: Readonly<Record<string, unknown>>,
): boolean {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((key) => a[key] === b[key]);
}

/** Asks GitHub for the token `request` names and checks it grants exactly that. */
export async function mint(request: TokenRequest, jwt: string, fetchFn: Fetch): Promise<Granted> {
  const first = request.repositories[0];
  const installation = field(
    await github(fetchFn, jwt, {
      method: "GET",
      path: `/repos/${request.owner}/${first}/installation`,
    }),
    "id",
  );
  if (typeof installation !== "number") {
    throw new MintError(`GitHub's installation of ${request.owner}/${first} has no id`);
  }
  const answer = await github(fetchFn, jwt, {
    body: { permissions: request.permissions, repositories: request.repositories },
    method: "POST",
    path: `/app/installations/${installation}/access_tokens`,
  });
  const token = field(answer, "token");
  const expiresAt = field(answer, "expires_at");
  const permissions = field(answer, "permissions");
  const repositories = field(answer, "repositories");
  if (typeof token !== "string" || token === "" || typeof expiresAt !== "string") {
    throw new MintError("GitHub's answer has no token or no expires_at");
  }
  const asked = { ...IMPLIED, ...request.permissions };
  if (
    typeof permissions !== "object" ||
    permissions === null ||
    !sameEntries(asked, permissions as Readonly<Record<string, unknown>>)
  ) {
    throw new MintError(
      `GitHub granted ${JSON.stringify(permissions)}, not ${JSON.stringify(asked)}: nothing written`,
    );
  }
  const names = Array.isArray(repositories)
    ? repositories.map((repo: unknown) => field(repo, "name"))
    : [];
  if (
    names.length !== request.repositories.length ||
    !request.repositories.every((name) => names.includes(name))
  ) {
    throw new MintError(
      `GitHub granted repositories ${JSON.stringify(names)}, not ${JSON.stringify(request.repositories)}`,
    );
  }
  return { expiresAt, token };
}

export async function main(
  argv: readonly string[],
  env: Readonly<Record<string, string | undefined>>,
  fetchFn: Fetch,
  nowSeconds: number,
): Promise<number> {
  try {
    const request = parseRequest(argv, env["CI_PIPELINE_EVENT"]);
    const appId = env["GH_APP_ID"] ?? "";
    const pem = env["GH_APP_PEM"] ?? "";
    if (appId === "" || pem === "") {
      throw new MintError("GH_APP_ID or GH_APP_PEM is empty: the gh_app_* secrets");
    }
    const granted = await mint(request, appJwt(appId, pem, nowSeconds), fetchFn);
    await mkdir(dirname(request.out), { mode: 0o700, recursive: true });
    await writeFile(request.out, `${granted.token}\n`, { flag: "wx", mode: 0o600 });
    const permissions = Object.entries(request.permissions).map(
      ([name, level]) => `${name}=${level}`,
    );
    process.stdout.write(
      `${request.out}: ${request.owner}/{${request.repositories.join(",")}} ${permissions.join(" ")}, until ${granted.expiresAt}\n`,
    );
    return 0;
  } catch (error) {
    if (error instanceof UsageError) {
      process.stderr.write(`gh-app-token.ts: ${error.message}\n`);
      return 2;
    }
    if (error instanceof MintError) {
      process.stderr.write(`gh-app-token.ts: ${error.message}\n`);
      return 1;
    }
    throw error;
  }
}

if (import.meta.main) {
  process.exit(
    await main(process.argv.slice(2), process.env, fetch, Math.floor(Date.now() / 1000)),
  );
}
