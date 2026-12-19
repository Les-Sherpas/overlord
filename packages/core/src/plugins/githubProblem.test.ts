import type { SuggestionProblem } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { githubProblems } from "./githubProblem";

const SCOPE_MESSAGE =
  "Your token has not been granted the required scopes to execute this query. The 'projectsV2' field requires one of the following scopes: ['read:project'], but your token has only been granted the: ['repo', 'read:org'] scopes.";

function scopeProblem(name: string | null, message = SCOPE_MESSAGE): SuggestionProblem {
  return {
    code: "permission_denied",
    message,
    github: {
      granted: ["repo", "read:org"],
      kind: "missing_scope",
      needed: ["read:project"],
      token: { kind: "account", name },
    },
    source: name === null ? "the active gh account" : `gh account ${name}`,
    token: { kind: "account", name },
  };
}

const at = (ts: number) => `@${ts}`;

describe("githubProblems", () => {
  it("shows a missing scope repeated for each projects field once, with the gh command that grants it", () => {
    const shown = githubProblems([scopeProblem("octo-bot"), scopeProblem("octo-bot")], at);
    expect(shown).toEqual([
      {
        cause: "its GitHub token lacks the read:project scope",
        command: "gh auth switch -u octo-bot && gh auth refresh -h github.com -s read:project",
        key: expect.any(String),
        link: null,
        message: SCOPE_MESSAGE,
        title: "Can't list projects for octo-bot",
        tokenHelps: true,
      },
    ]);
  });

  it("keeps distinct failures apart and each distinct message of one failure once", () => {
    const shown = githubProblems(
      [scopeProblem(null), scopeProblem("octo-bot"), scopeProblem(null, "second words")],
      at,
    );
    expect(shown.map((p) => p.title)).toEqual([
      "Can't list projects for the active gh account",
      "Can't list projects for octo-bot",
    ]);
    expect(shown[0]?.command).toBe("gh auth refresh -h github.com -s read:project");
    expect(shown[0]?.message).toBe(`${SCOPE_MESSAGE}\nsecond words`);
  });

  it("names the App's missing permissions with its installations page", () => {
    const [shown] = githubProblems(
      [
        {
          code: "permission_denied",
          message: "Resource not accessible by integration",
          github: {
            app: "overlord-acme",
            kind: "app_permissions",
            missing: ["issues: read", "organization_projects: read"],
            owner: "acme",
          },
          source: "Overlord's GitHub App",
          token: { kind: "app", name: "overlord-acme" },
        },
      ],
      at,
    );
    expect(shown).toMatchObject({
      cause: "Overlord's GitHub App lacks Issues/Projects read on acme",
      command: null,
      link: {
        href: "https://github.com/organizations/acme/settings/installations",
        steps: "grant Issues: Read-only and Projects: Read-only in the App's permissions",
      },
      title: "Can't list projects for Overlord's GitHub App overlord-acme",
    });
  });

  it("says each other GitHub failure and, without one, the code in plain words", () => {
    const problem = (
      code: SuggestionProblem["code"],
      github: SuggestionProblem["github"],
    ): SuggestionProblem => ({
      code,
      message: code,
      github,
      source: "s",
      token: { kind: "plugin" },
    });
    const shown = githubProblems(
      [
        problem("permission_denied", { kind: "bad_credentials", token: { kind: "plugin" } }),
        problem("unavailable", { kind: "no_token" }),
        problem("rate_limited", { kind: "rate_limit", reset_ts: 1_700_000_000 }),
        problem("unavailable", null),
        problem("not_found", null),
        problem("upstream", null),
      ],
      at,
    );
    expect(shown.map((p) => p.cause)).toEqual([
      "GitHub refused its token (revoked or expired)",
      "no GitHub token is signed in",
      "GitHub's quota is spent until @1700000000",
      "GitHub could not be reached",
      "GitHub refused the request",
      "GitHub refused the request",
    ]);
    expect(shown[0]?.title).toBe("Can't list projects for this plugin's own token");
    expect(shown.every((p) => p.command === null && p.link === null)).toBe(true);
    expect(shown[3]?.tokenHelps).toBe(false);
  });
});
