// `bun test scripts/`: .gitleaks.toml's own rules, which the leaks job of .github/workflows/pr.yml adds to gitleaks'
// defaults. The job also runs the real gitleaks over a made-up secret; this pins the rule's shape without the binary.
import { describe, expect, test as it } from "bun:test";
import { randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

type Rule = { readonly id: string; readonly regex: string; readonly keywords: readonly string[] };

const CONFIG = Bun.TOML.parse(
  readFileSync(join(import.meta.dir, "..", ".gitleaks.toml"), "utf8"),
) as {
  readonly rules: readonly Rule[];
};

function rule(id: string): Rule {
  const found = CONFIG.rules.find((r) => r.id === id);
  if (found === undefined) {
    throw new Error(`.gitleaks.toml has no rule ${id}`);
  }
  return found;
}

/** A Google OAuth client secret's shape, built at run time so no literal sits in the tree for gitleaks to find. */
function clientSecret(): string {
  return `${"GOCSPX"}-${randomBytes(21).toString("base64url")}`;
}

describe("gcp-oauth-client-secret", () => {
  const google = rule("gcp-oauth-client-secret");
  const pattern = new RegExp(google.regex, "u");

  it("catches a Google OAuth client secret written as a Rust constant", () => {
    const secret = clientSecret();
    const line = `const CLIENT_SECRET: &str = "${secret}";`;
    expect(line.match(pattern)?.[0]).toBe(secret);
  });

  it("is reached through its keyword, which gitleaks matches on the lower-cased text", () => {
    const text = clientSecret().toLowerCase();
    expect(google.keywords.some((keyword) => text.includes(keyword))).toBe(true);
  });

  it("leaves the prefix alone when no secret follows it", () => {
    expect(pattern.test("a GOCSPX-… secret")).toBe(false);
    expect(pattern.test("GOCSPX-short")).toBe(false);
  });
});
