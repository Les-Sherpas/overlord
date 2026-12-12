import { describe, expect, it } from "vitest";
import {
  accessOptions,
  accessRowOf,
  allowedOf,
  entryMatches,
  formatAccess,
  parseAccess,
  roleAccessLines,
  roleTitle,
  summarizeAccess,
} from "./access";

describe("role access text", () => {
  it("reads names as an allow list, dashes as a deny list and nothing as no filter", () => {
    expect(parseAccess("")).toEqual({ mode: "all", names: [] });
    expect(parseAccess(" hindsight, exa ,hindsight")).toEqual({
      mode: "only",
      names: ["hindsight", "exa"],
    });
    expect(parseAccess("-slack, -exa")).toEqual({ mode: "except", names: ["slack", "exa"] });
  });

  it("lets an allowed name win over denials, as the daemon reads the list", () => {
    expect(parseAccess("exa,-slack")).toEqual({ mode: "only", names: ["exa"] });
  });

  it("writes back what it read", () => {
    for (const spec of ["", "a,b", "-a,-b"]) {
      expect(formatAccess(parseAccess(spec))).toBe(spec);
    }
  });
});

describe("what a role is allowed", () => {
  const installed = ["exa", "hindsight", "slack"];

  it("says all, the allowed ones, or all but the kept-out ones", () => {
    expect(summarizeAccess("mcp", parseAccess(""), installed).headline).toBe("All 3 servers");
    expect(summarizeAccess("mcp", parseAccess("exa"), installed)).toMatchObject({
      headline: "1 of 3 servers",
      listed: "allowed",
      names: ["exa"],
    });
    expect(summarizeAccess("skills", parseAccess("-slack"), installed)).toMatchObject({
      headline: "2 of 3 skills, all but 1",
      listed: "kept out",
    });
  });

  it("flags a name nothing installed answers to, and counts a glob by what it matches", () => {
    const summary = summarizeAccess("skills", parseAccess("git-*,gone"), [
      "git-pr",
      "git-log",
      "x",
    ]);
    expect(summary.headline).toBe("2 of 3 skills");
    expect(summary.unknown).toEqual(["gone"]);
    expect(allowedOf(parseAccess("git-*"), ["git-pr", "x"])).toEqual(["git-pr"]);
    expect(entryMatches("a.c*", "a.cd")).toBe(true);
    expect(entryMatches("a.c*", "abcd")).toBe(false);
  });

  it("offers the installed names first, then held entries that are none of them", () => {
    expect(accessOptions(["a", "b"], ["c", "a"])).toEqual(["a", "b", "c"]);
  });
});

describe("role access rows", () => {
  it("knows the role and the kind of a row and titles the role from its label", () => {
    expect(accessRowOf({ id: "sessions.skills.worker" })).toEqual({
      kind: "skills",
      role: "worker",
    });
    expect(accessRowOf({ id: "model.fallback" })).toBeNull();
    expect(roleTitle("MCP servers of the main session")).toBe("Main session");
    expect(roleTitle("Skills of the reviewers")).toBe("Reviewers");
  });
});

describe("the summary of every role", () => {
  it("lines up each role's servers and skills from its rows and waits for a list not read", () => {
    const row = (id: string, label: string, value: string) =>
      ({ id, label, value }) as unknown as Parameters<typeof roleAccessLines>[0][number];
    const lines = roleAccessLines(
      [
        row("sessions.mcp.lead", "MCP servers of the main session", "exa"),
        row("sessions.skills.lead", "Skills of the main session", ""),
        row("sessions.mcp.worker", "MCP servers of the sessions", ""),
      ],
      { mcp: ["exa", "slack"], skills: undefined },
    );
    expect(lines.map((l) => l.title)).toEqual(["Main session", "Sessions"]);
    expect(lines[0]?.mcp?.headline).toBe("1 of 2 servers");
    expect(lines[0]?.skills).toBeNull();
    expect(lines[1]?.mcp?.headline).toBe("All 2 servers");
  });
});

describe("a skill entry that names no installed skill", () => {
  it("is unknown and counts in no total", () => {
    expect(
      summarizeAccess("skills", parseAccess("@gone,mine"), ["mine", "feature"]).unknown,
    ).toEqual(["@gone"]);
    expect(summarizeAccess("skills", parseAccess("@gone,mine"), ["mine", "feature"]).headline).toBe(
      "1 of 2 skills",
    );
  });
});
