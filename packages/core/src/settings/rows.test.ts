import type { SettingRow } from "@overlord/api/client/types.gen";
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
  sectionGroup,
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

  it("warns about unknown MCP readers even when the panel is a known reader", () => {
    expect(loses(sealed({ refs: false, usedBy: [reader("panel", "overlord")] }))).toBe(
      `Panel loses it at its next use. ${REFS_UNKNOWN}`,
    );
  });

  it("says on delete that nothing reads it, or that its readers are unknown", () => {
    expect(loses(sealed({}))).toBe("Nothing reads it.");
    expect(loses(sealed({ refs: false }))).toBe(REFS_UNKNOWN);
  });
});

describe("a section's parts", () => {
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
    value: "on",
    visible: true,
    ...o,
  });

  it("splits Roles by the part the server names, the untitled rows first", () => {
    const rows = [
      row("prompt.voice", "Roles", { part: "Voice" }),
      row("sessions.mcp.lead", "Roles"),
      row("prompt.chat-titles", "Roles", { part: "Task prompts" }),
      row("user.name", "Roles", { part: "Names" }),
      row("workspace.name", "Roles", { part: "Names" }),
    ];
    expect(partsOf("Roles", rows).map((p) => [p.title, p.shown.map((s) => s.row.id)])).toEqual([
      [null, ["sessions.mcp.lead"]],
      ["Voice", ["prompt.voice"]],
      ["Task prompts", ["prompt.chat-titles"]],
      ["Names", ["user.name", "workspace.name"]],
    ]);
  });

  it("names a term's kind in Vocabulary, folded, in the workspace's order", () => {
    const rows = [
      row("vocab.state.ticket.queued", "Vocabulary", { control: { k: "text" } }),
      row("vocab.ticket", "Vocabulary", { control: { k: "text" } }),
    ];
    expect(
      partsOf("Vocabulary", rows).map((p) => [p.title, p.fold, p.shown.map((s) => s.row.id)]),
    ).toEqual([
      ["Words", true, ["vocab.ticket"]],
      ["Task states", true, ["vocab.state.ticket.queued"]],
    ]);
  });

  it("keeps the Roles and Integrations sections, which draw more than rows, when no row is visible", () => {
    expect(sectionGroup("Integrations", []).parts).toEqual([]);
    expect(sectionGroup("Roles", [row("x", "Roles", { visible: false })]).parts).toEqual([]);
  });

  it("gathers only the changed rows when asked, as one group of the section", () => {
    const rows = [
      row("a", "Merge", { changed: true }),
      row("b", "Merge"),
      row("c", "Panel", { changed: true }),
    ];
    const group = sectionGroup("Merge", rows, true);
    expect(group.section).toBe("Merge");
    expect(group.parts.flatMap((p) => p.shown.map((s) => s.row.id))).toEqual(["a"]);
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
