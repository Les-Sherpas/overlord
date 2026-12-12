/**
 * The web's wire against Vigie's (design spec §10.2 item 2): while `vigie.enabled` is on, overlordd forwards Vigie's
 * answers, `tickets` removed, so the web's zod schemas (`packages/api/src/client/`, generated from overlordd's `openapi.json`) must
 * accept what Vigie answers. Run by `just web-gate` (`bun run vigie-client-check`) after `gen`:
 *
 * 1. generates a hey-api zod client from the pinned Vigie document, `crates/overlord/tests/fixtures/vigie-openapi.json`
 *    (`just vigie-contract` refreshes it), into `node_modules/.cache/vigie-client/`, where it finds this package's zod;
 * 2. takes the answer fixture of every forwarded route, `crates/overlord/tests/fixtures/vigie-answers.json`, which
 *    `vigie_contract.rs` holds to both documents;
 * 3. parses each with Vigie's generated schema for its route, then, `tickets` removed, with the web's schema for the
 *    route overlordd serves it on.
 *
 * Both clients name an operation's response schema from its method and path, as `zGetApiTodosByIdResponse` is
 * `GET /api/todos/{id}`.
 */
import { spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

type Parser = {
  safeParse: (data: unknown) => { success: boolean; error?: { issues: unknown[] } };
  shape?: Record<string, Parser>;
};

type Answer = {
  overlord: string;
  vigie: string;
  status: number;
  body: unknown;
  /** The field of overlordd's answer that holds this body (the settings page's `rows`). */
  within?: string;
};

const pkg = join(import.meta.dir, "..");
const fixtures = join(pkg, "..", "..", "crates", "overlord", "tests", "fixtures");
const pinned = join(fixtures, "vigie-openapi.json");
const out = join(pkg, "node_modules", ".cache", "vigie-client");

/** `GET /api/todos/{id}/hand-off` as the generator names its response schema: `zGetApiTodosByIdHandOffResponse`. */
function schemaName(route: string): string {
  const [method = "", path = ""] = route.split(" ");
  const words = path
    .split("/")
    .filter(Boolean)
    .map((segment) => {
      const param = /^\{(.+)\}$/u.exec(segment);
      const text = param?.[1] ?? segment;
      const pascal = text
        .split(/[-_]/u)
        .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
        .join("");
      return param ? `By${pascal}` : pascal;
    });
  return `z${method.charAt(0)}${method.slice(1).toLowerCase()}${words.join("")}Response`;
}

function withoutTickets(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(withoutTickets);
  }
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value)
        .filter(([key]) => key !== "tickets")
        .map(([key, field]) => [key, withoutTickets(field)]),
    );
  }
  return value;
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const config = join(out, "openapi-ts.config.ts");
writeFileSync(
  config,
  `export default ${JSON.stringify({
    input: pinned,
    output: join(out, "client"),
    plugins: [{ name: "zod", definitions: true }],
  })};\n`,
);
const generated = spawnSync("bunx", ["openapi-ts", "-f", config], {
  cwd: join(pkg, "tools", "openapi-gen"),
  stdio: "inherit",
});
if (generated.status !== 0) {
  throw new Error(`openapi-ts did not generate the client of ${pinned}`);
}

type Schemas = Record<string, Parser | undefined>;
const vigie = (await import(join(out, "client", "zod.gen.ts"))) as Schemas;
const ours = (await import(join(pkg, "src", "client", "zod.gen.ts"))) as Schemas;
const answers = JSON.parse(readFileSync(join(fixtures, "vigie-answers.json"), "utf8")) as Answer[];

const failures: string[] = [];
for (const answer of answers) {
  if (answer.status !== 200) {
    failures.push(`${answer.vigie}: the check parses 2xx answers; got ${answer.status}`);
    continue;
  }
  const theirs = vigie[schemaName(answer.vigie)];
  if (!theirs) {
    failures.push(`${answer.vigie}: Vigie's client has no ${schemaName(answer.vigie)}`);
  } else {
    const parsed = theirs.safeParse(answer.body);
    if (!parsed.success) {
      failures.push(
        `${answer.vigie}: not parsed by Vigie's own client: ${JSON.stringify(parsed.error?.issues)}`,
      );
    }
  }
  const name = schemaName(answer.overlord);
  let ours_ = ours[name];
  if (answer.within) {
    ours_ = ours_?.shape?.[answer.within];
  }
  if (!ours_) {
    failures.push(
      `${answer.overlord}: the web's client has no ${name}${answer.within ? `.${answer.within}` : ""}`,
    );
    continue;
  }
  const parsed = ours_.safeParse(withoutTickets(answer.body));
  if (!parsed.success) {
    failures.push(
      `${answer.overlord}: Vigie's answer is not the web's: ${JSON.stringify(parsed.error?.issues)}`,
    );
  }
}
if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log(
  `vigie-client-check: ${answers.length} Vigie answers parsed by Vigie's client and the web's`,
);
