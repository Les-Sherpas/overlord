import type { RoleAccess, SettingRow } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import {
  accessOptions,
  accessRowOf,
  allowanceOf,
  allowedOf,
  entryMatches,
  formatAccess,
  parseAccess,
  roleAllowance,
  switchRowOf,
  verbAllowance,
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

  it("keeps both allowed names and their exceptions", () => {
    expect(parseAccess("fruit-*,-fruit-pear")).toEqual({
      excluded: ["fruit-pear"],
      mode: "mixed",
      names: ["fruit-*"],
    });
  });

  it("writes back what it read", () => {
    for (const spec of ["", "a,b", "-a,-b", "fruit-*,-fruit-pear"]) {
      expect(formatAccess(parseAccess(spec))).toBe(spec);
    }
  });
});

describe("what a role is allowed, name by name", () => {
  const installed = ["exa", "hindsight", "slack"];

  it("puts every installed name in one list: allowed, not allowed, or turned off for every role", () => {
    expect(allowanceOf(parseAccess(""), installed, [])).toEqual({
      allowed: installed,
      notAllowed: [],
      off: [],
      unknown: [],
    });
    expect(allowanceOf(parseAccess("exa,hindsight"), installed, ["hindsight"])).toEqual({
      allowed: ["exa"],
      notAllowed: ["slack"],
      off: ["hindsight"],
      unknown: [],
    });
    expect(allowanceOf(parseAccess("-slack"), installed, ["slack"])).toMatchObject({
      allowed: ["exa", "hindsight"],
      notAllowed: ["slack"],
      off: [],
    });
  });

  it("matches a glob by what it covers, and lists an entry nothing installed answers to as not installed", () => {
    const skills = ["git-pr", "git-log", "x"];
    expect(allowanceOf(parseAccess("git-*,gone"), skills, [])).toEqual({
      allowed: ["git-pr", "git-log"],
      notAllowed: ["x"],
      off: [],
      unknown: ["gone"],
    });
    expect(allowanceOf(parseAccess("-gone"), skills, []).unknown).toEqual(["gone"]);
    expect(allowedOf(parseAccess("git-*"), ["git-pr", "x"])).toEqual(["git-pr"]);
    expect(entryMatches("a.c*", "a.cd")).toBe(true);
    expect(entryMatches("a.c*", "abcd")).toBe(false);
  });

  it("shows a harmless exception inside an allowed family, and keeps unknown exceptions distinct", () => {
    const names = ["fruit-apple", "fruit-pear", "vegetable-carrot"];
    for (const kind of ["mcp", "skills"] as const) {
      expect(allowanceOf(parseAccess("fruit-*,-fruit-pear,-fruit-plum"), names, [], kind)).toEqual({
        allowed: ["fruit-apple"],
        notAllowed: ["fruit-pear", "vegetable-carrot"],
        off: [],
        unknown: ["-fruit-plum"],
      });
    }
  });

  it("gives a role its own verbs and, as not allowed, every other role's verb once, sorted", () => {
    const verbs: RoleAccess["verbs"] = [
      { role: "worker", verbs: [{ name: "subject_note", summary: "Add a note." }] },
      {
        role: "documentalist",
        verbs: [
          { name: "doc_read", summary: "Read a document." },
          { name: "subject_note", summary: "Add a note." },
        ],
      },
      { role: "orchestrator", verbs: [{ name: "merge_call", summary: "Call a slot." }] },
    ];
    expect(verbAllowance(verbs, "worker")).toEqual({
      allowed: [{ name: "subject_note", summary: "Add a note." }],
      notAllowed: ["doc_read", "merge_call"],
    });
    expect(verbAllowance(verbs, "lead")).toEqual({
      allowed: [],
      notAllowed: ["doc_read", "merge_call", "subject_note"],
    });
  });

  it("offers the installed names first, then held entries that are none of them", () => {
    expect(accessOptions(["a", "b"], ["c", "a"])).toEqual(["a", "b", "c"]);
  });
});

describe("role access rows", () => {
  it("knows the role and the kind of a row", () => {
    expect(accessRowOf({ id: "sessions.skills.worker" })).toEqual({
      kind: "skills",
      role: "worker",
    });
    expect(accessRowOf({ id: "model.fallback" })).toBeNull();
  });

  it("knows the role of a server-browser switch, which is no list", () => {
    expect(switchRowOf({ id: "sessions.browser.worker" })).toEqual({
      label: "Server browser",
      role: "worker",
    });
    expect(switchRowOf({ id: "sessions.lenses.documentalist" })).toEqual({
      label: "Lenses",
      role: "documentalist",
    });
    expect(switchRowOf({ id: "sessions.mcp.worker" })).toBeNull();
    expect(accessRowOf({ id: "sessions.browser.worker" })).toBeNull();
    expect(accessRowOf({ id: "sessions.lenses.worker" })).toBeNull();
  });
});

describe("a role's allowance from its rows and the read", () => {
  const row = (id: string, value: string) => ({ id, value }) as unknown as SettingRow;
  const read: RoleAccess = {
    servers: ["exa", "slack"],
    serversOff: [],
    sessions: [
      { current: false, name: "Ann", role: "worker" },
      { current: true, name: "Bob", role: "worker" },
      { current: false, name: "Lead", role: "lead" },
    ],
    skills: ["research", "lint-fix"],
    skillsOff: ["lint-fix"],
    verbs: [{ role: "worker", verbs: [{ name: "subject_note", summary: "Add a note." }] }],
    verbsError: null,
  };
  const rows = [
    row("sessions.mcp.lead", "slack"),
    row("sessions.mcp.worker", "exa"),
    row("sessions.skills.worker", "-research"),
  ];

  it("reads the role's own rows, each kind against its installed and turned-off names", () => {
    const worker = roleAllowance("worker", rows, read);
    expect(worker.mcp).toMatchObject({ allowed: ["exa"], notAllowed: ["slack"] });
    expect(worker.skills).toMatchObject({
      allowed: [],
      notAllowed: ["research"],
      off: ["lint-fix"],
    });
    expect(worker.verbs?.allowed.map((v) => v.name)).toEqual(["subject_note"]);
    expect(worker.awaitingRestart).toEqual(["Ann"]);
    expect(roleAllowance("lead", rows, read).skills).toBeNull();
  });

  it("waits on every kind while the read is not in", () => {
    expect(roleAllowance("worker", rows, undefined)).toEqual({
      awaitingRestart: [],
      mcp: null,
      skills: null,
      verbs: null,
      verbsError: null,
    });
  });

  it("gives no verbs but the read's reason when it could not list them, and the names still", () => {
    const worker = roleAllowance("worker", rows, {
      ...read,
      verbs: [],
      verbsError: "the catalogue failed",
    });
    expect(worker.verbs).toBeNull();
    expect(worker.verbsError).toBe("the catalogue failed");
    expect(worker.mcp).toMatchObject({ allowed: ["exa"] });
  });
});
