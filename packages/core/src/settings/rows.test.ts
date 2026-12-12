import type { SettingRow, SettingsTab } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import {
  description,
  history,
  landing,
  loses,
  needed,
  partsOf,
  REFS_UNKNOWN,
  readers,
  tabGroups,
  warningIsCallout,
} from "./rows";

type Sealed = NonNullable<SettingRow["sealed"]>;

const sealed = (o: Partial<Sealed>): Sealed => ({
  hint: null,
  lastReadTs: null,
  refs: true,
  rotatedBy: null,
  rotatedTs: null,
  scope: "perso",
  scopeWide: [],
  setTs: null,
  stored: false,
  usedBy: [],
  ...o,
});

const use = (consumer: string, active: boolean): Sealed["usedBy"][number] => ({
  active,
  applies: "live",
  consumer,
  note: "",
  via: "overlord",
});

describe("a secret's need", () => {
  it("is needed only while a reader that runs now goes without it", () => {
    expect(needed(sealed({ usedBy: [use("scout", true)] }))).toBe(true);
    expect(needed(sealed({ usedBy: [use("scout", false)] }))).toBe(false);
    expect(needed(sealed({ stored: true, usedBy: [use("scout", true)] }))).toBe(false);
    expect(needed(sealed({ scopeWide: ["argocd"] }))).toBe(false);
  });

  it("names a reader that is off as off", () => {
    expect(readers(sealed({ usedBy: [use("scout", false), use("ntfy", true)] }))).toBe(
      "Used by scout (off) · ntfy",
    );
  });
});

describe("a row's description", () => {
  const note = (text: string): string =>
    description({
      applies: "live",
      changed: false,
      control: { k: "text" },
      id: "x",
      label: "X",
      note: text,
      section: "Panel",
      source: "s",
      tab: "panel",
      value: "",
      visible: true,
    });

  it("starts with a capital, but leaves a lowercase name or a code token as it is", () => {
    expect(note("off: nothing runs")).toBe("Off: nothing runs.");
    expect(note("w1 restarts on it")).toBe("w1 restarts on it.");
    expect(note("overlordd reads it")).toBe("overlordd reads it.");
  });
});

/** Noon UTC on 2026-11-23, 25 and 27, in seconds: the same day in any timezone `day` reads it in. */
const NOV_23 = 1795435200;
const NOV_25 = 1795608000;
const NOV_27 = 1795780800;

const reader = (
  consumer: string,
  via: Sealed["usedBy"][number]["via"],
  applies: "live" | "restart" = "live",
): Sealed["usedBy"][number] => ({ active: true, applies, consumer, note: "", via });

describe("a secret's history", () => {
  it.each([
    ["not stored", sealed({ setTs: NOV_23 }), ""],
    ["stored with no set stamp", sealed({ stored: true }), ""],
    ["set, never read", sealed({ setTs: NOV_23, stored: true }), "Set 2026-11-23 · never read"],
    [
      "set by someone, a rotation stamp no later than the set",
      sealed({ rotatedBy: "octocat", rotatedTs: NOV_23, setTs: NOV_23, stored: true }),
      "Set 2026-11-23 by octocat · never read",
    ],
    [
      "rotated later by someone, then read",
      sealed({
        lastReadTs: NOV_27,
        rotatedBy: "octocat",
        rotatedTs: NOV_25,
        setTs: NOV_23,
        stored: true,
      }),
      "Set 2026-11-23 · rotated 2026-11-25 by octocat · read 2026-11-27",
    ],
  ])("%s", (_, given, said) => {
    expect(history(given)).toBe(said);
  });
});

describe("what a secret's readers are told", () => {
  it("says when each reader gets a new value, by how it reads it", () => {
    expect(
      landing(
        sealed({
          usedBy: [
            reader("scout", "header"),
            reader("ntfy", "env"),
            reader("mail", "oauth"),
            reader("panel", "overlord"),
            reader("backup", "overlord", "restart"),
          ],
        }),
      ),
    ).toBe(
      "Scout reads it at its next connect · ntfy reads it at its next start · mail reads it when the MCP config is " +
        "written again · panel reads it at its next use · backup reads it at its next restart.",
    );
  });

  it("names the scope-wide readers, and says when nothing reads it or the readers are unknown", () => {
    expect(landing(sealed({ scopeWide: ["argocd", "gh"] }))).toBe(
      "Argocd, gh at their next start (whole scope).",
    );
    expect(landing(sealed({}))).toBe("Nothing reads it yet.");
    expect(landing(sealed({ refs: false }))).toBe(`Nothing reads it yet. ${REFS_UNKNOWN}`);
  });

  it("warns on delete who loses it and when: a header reader its header, the others the value", () => {
    expect(
      loses(
        sealed({
          scopeWide: ["argocd"],
          usedBy: [
            reader("scout", "header"),
            reader("ntfy", "env"),
            reader("mail", "oauth"),
            reader("panel", "overlord"),
            reader("backup", "overlord", "restart"),
          ],
        }),
      ),
    ).toBe(
      "Scout loses its header at its next connect; ntfy loses it at its next start; mail loses it when the MCP " +
        "config is written again; panel loses it at its next use; backup loses it at its next restart; argocd " +
        "lose it from their env at their next start.",
    );
  });

  it("says on delete that nothing reads it, or that its readers are unknown", () => {
    expect(loses(sealed({}))).toBe("Nothing reads it.");
    expect(loses(sealed({ refs: false }))).toBe(REFS_UNKNOWN);
  });
});

describe("the Models and Roles sections", () => {
  const row = (
    id: string,
    section: SettingRow["section"],
    o: Partial<SettingRow> = {},
  ): SettingRow => ({
    applies: "live",
    changed: false,
    control: { k: "switch" },
    id,
    label: id,
    note: "",
    section,
    source: "s",
    tab: "sessions",
    value: "on",
    visible: true,
    ...o,
  });
  const rows = [
    row("model.fallback", "Models", { control: { k: "text" } }),
    row("anthropic429.mimic", "Models"),
    row("mimic.url", "Models"),
    row("mimic.key", "Models"),
    row("workspace.name", "Roles", { control: { k: "text" } }),
    row("model.agent.Ann", "Models", { control: { k: "model" } }),
    row("reviewers.pool_size", "Roles", { control: { k: "number", min: 1 } }),
  ];
  const inSection = (section: SettingRow["section"]) => rows.filter((r) => r.section === section);

  it("draws the models, then the providers' rows apart", () => {
    const parts = partsOf("Models", inSection("Models"));
    expect(parts.map((p) => [p.title, p.shown.map((s) => s.row.id)])).toEqual([
      [null, ["model.agent.Ann"]],
      ["Providers", ["model.fallback", "anthropic429.mimic", "mimic.url", "mimic.key"]],
    ]);
  });

  it("splits the roles into the workspace and the reviewers", () => {
    const parts = partsOf("Roles", inSection("Roles"));
    expect(parts.map((p) => [p.title, p.shown.map((s) => s.row.id)])).toEqual([
      ["Workspace", ["workspace.name"]],
      ["Reviewers", ["reviewers.pool_size"]],
    ]);
  });

  it("names the workspace part in the workspace's own word, read from its Vocabulary rows", () => {
    const term = row("vocab.workspace", "Vocabulary", {
      control: { k: "text" },
      tab: "panel",
      value: "colony|colonies",
    });
    const [, roles] = tabGroups(
      { groups: ["Models", "Roles"], id: "sessions", label: "Agents", lead: "" },
      [...rows, term],
    );
    const [first] = roles?.parts ?? [];
    expect(first?.title).toBe("Colony");
  });

  it("keeps the MCP servers and Skills sections, which hold no row, out of Changed only", () => {
    const tab: SettingsTab = {
      groups: ["MCP servers", "Skills", "Role access"],
      id: "tools",
      label: "MCP & skills",
      lead: "",
    };
    expect(tabGroups(tab, []).map((g) => g.section)).toEqual(["MCP servers", "Skills"]);
    expect(tabGroups(tab, [], true)).toEqual([]);
  });

  it("draws Role access one role at a time, its servers then its skills, each labelled by what it lists", () => {
    const access = (id: string, label: string) =>
      row(id, "Role access", {
        control: { k: "access", kind: id.includes(".mcp.") ? "mcp" : "skills" },
        label,
      });
    const parts = partsOf("Role access", [
      access("sessions.mcp.lead", "MCP servers of the main session"),
      access("sessions.skills.lead", "Skills of the main session"),
      access("sessions.mcp.worker", "MCP servers of the sessions"),
      access("sessions.skills.worker", "Skills of the sessions"),
    ]);
    expect(parts.map((p) => p.title)).toEqual(["Main session", "Sessions"]);
    expect(parts[0]?.shown.map((s) => s.label)).toEqual(["Servers", "Skills"]);
  });
});

describe("a row's warning", () => {
  const row = (control: SettingRow["control"]): SettingRow => ({
    applies: "live",
    changed: false,
    control,
    id: "x",
    label: "X",
    note: "",
    section: "S",
    source: "s",
    tab: "t",
    value: "",
    visible: true,
    warning: "w",
  });

  it("is a callout on every row but a prompt's, whose warning is the default moving under the override", () => {
    expect(warningIsCallout(row({ k: "text" }))).toBe(true);
    expect(warningIsCallout(row({ k: "switch" }))).toBe(true);
    expect(warningIsCallout(row({ k: "prompt" }))).toBe(false);
  });
});
