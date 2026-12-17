import type { SettingRow, Settings } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { partsOf } from "./rows";
import {
  changedRows,
  currentSectionId,
  legacyTarget,
  OWN_PANES,
  PERSONAL_IDS,
  pageSearch,
  paneHeading,
  paneIds,
  sectionId,
  settingsSections,
} from "./sections";
import { sectionMeta } from "./story-fixture";

const row = (
  o: Partial<SettingRow> & Pick<SettingRow, "id" | "label" | "section">,
): SettingRow => ({
  applies: "live",
  changed: false,
  control: { k: "switch" },
  note: "n",
  set: ["x"],
  source: "s",
  value: "off",
  visible: true,
  ...o,
});

const DATA: Settings = {
  rows: [
    row({
      changed: true,
      default: "off",
      id: "merge.fast",
      label: "Fast path",
      section: "Merge",
      value: "on",
    }),
    row({ id: "merge.auto", label: "Auto merge", section: "Merge" }),
    row({
      control: { k: "action", label: "Add a secret…" },
      id: "secret.key",
      key: { add: [], path: "/k", recipient: "age1…", state: "missing" },
      label: "Key",
      section: "Security",
      value: null,
    }),
    row({ changed: true, id: "panel.x", label: "X", section: "Panel", value: "on" }),
    row({ id: "memory.hidden", label: "Hidden", section: "Memory", visible: false }),
  ],
  sections: sectionMeta("Merge", "Security", "Memory", "Panel"),
};

describe("the settings sections", () => {
  it("slugs a section's title into its id", () => {
    expect(sectionId("Backup")).toBe("backup");
    expect(sectionId("Secrets & backup")).toBe("secrets-backup");
  });

  it("reads an old section id as the section it went to", () => {
    expect(currentSectionId("roles-models")).toBe("models");
    expect(currentSectionId("role-access")).toBe("roles");
    expect(currentSectionId("roles")).toBe("roles");
    for (const [old, now] of [
      ["capacity", "supervision"],
      ["task-prompts", "roles"],
      ["prompts", "roles"],
      ["voice", "roles"],
      ["mcp-servers", "integrations"],
      ["skills", "integrations"],
      ["plugins", "integrations"],
      ["marketplaces", "integrations"],
      ["mcp-logins", "integrations"],
      ["vigie", "integrations"],
      ["scouts", "integrations"],
      ["schedules", "automation"],
      ["backup", "automation"],
      ["telemetry", "automation"],
      ["upgrade", "automation"],
      ["janitor", "automation"],
      ["secrets", "security"],
      ["experimental", "panel"],
    ] as const) {
      expect(currentSectionId(old), old).toBe(now);
    }
  });

  it("lists the sections that hold a visible row, in the payload's order, with their changed counts", () => {
    expect(settingsSections(DATA).map((s) => [s.id, s.name, s.changed])).toEqual([
      ["merge", "Merge", 1],
      ["security", "Security", 0],
      ["panel", "Panel", 1],
    ]);
  });

  it("takes each section's title and line from the payload", () => {
    const [merge] = settingsSections(DATA);
    expect(merge?.title).toBe("Merging and GitHub");
    expect(merge?.lead).toBe("Who may merge and push, and what CI counts.");
  });

  it("draws Roles and Integrations even while no row of them is visible", () => {
    const data: Settings = {
      rows: [row({ id: "merge.auto", label: "Auto merge", section: "Merge" })],
      sections: sectionMeta("Models", "Roles", "Merge", "Integrations"),
    };
    expect(settingsSections(data).map((s) => s.id)).toEqual(["roles", "merge", "integrations"]);
  });

  it("says on Security that a missing key keeps every secret unread", () => {
    const security = settingsSections(DATA).find((s) => s.id === "security");
    expect(security?.alert).toBe("key missing: no secret can be read");
    expect(settingsSections(DATA).find((s) => s.id === "merge")?.alert).toBeUndefined();
  });

  it("gathers the changed rows in section order", () => {
    expect(changedRows(DATA).map((r) => r.id)).toEqual(["merge.fast", "panel.x"]);
  });

  it("sends an old /settings link to Changed, the section its tab went to, or the start", () => {
    expect(legacyTarget({ tab: "panel" })).toEqual({ section: "panel" });
    expect(legacyTarget({ changed: 1, tab: "panel" })).toEqual({ section: "changed" });
    expect(legacyTarget({ q: "path" })).toEqual({ q: "path" });
    expect(legacyTarget({ q: "path", tab: "panel" })).toEqual({ q: "path", section: "panel" });
    expect(legacyTarget({ tab: "nope" })).toEqual({});
    expect(legacyTarget({ tab: "cloud" })).toEqual({ section: "security" });
    expect(legacyTarget({ tab: "sessions" })).toEqual({ section: "roles" });
    expect(legacyTarget({ tab: "prompts" })).toEqual({ section: "roles" });
    expect(legacyTarget({ tab: "tools" })).toEqual({ section: "integrations" });
    expect(legacyTarget({ tab: "data" })).toEqual({ section: "automation" });
    expect(legacyTarget({ tab: "experimental" })).toEqual({ section: "panel" });
  });

  it("writes a section and a search into the page's search, leaving out what is empty", () => {
    expect(pageSearch("merge", "path")).toEqual({ q: "path", section: "merge" });
    expect(pageSearch("", "")).toEqual({});
    expect(pageSearch("", undefined)).toEqual({});
  });
});

describe("the Security section's alert", () => {
  const key = (state: "ok" | "missing" | "empty" | "mismatch"): SettingRow =>
    row({
      control: { k: "action", label: "Add a secret…" },
      id: "secret.key",
      key: { add: [], path: "/k", recipient: "age1…", state },
      label: "Key",
      section: "Security",
      value: null,
    });
  const secret = (name: string, stored: boolean, active: boolean): SettingRow =>
    row({
      control: { k: "secret" },
      id: `secret.perso.${name}`,
      label: name,
      sealed: {
        hint: null,
        lastReadTs: null,
        refs: true,
        rotatedBy: null,
        rotatedTs: null,
        scope: "perso",
        scopeWide: [],
        setTs: null,
        stored,
        usedBy: [{ active, applies: "live", consumer: "scout", note: "", via: "env" }],
      },
      section: "Security",
      value: null,
    });
  const alertOf = (rows: SettingRow[]): string | undefined =>
    settingsSections({
      rows,
      sections: sectionMeta("Security"),
    })[0]?.alert;

  it("says a wrong key keeps every secret unread", () => {
    expect(alertOf([key("mismatch")])).toBe("wrong key: no secret can be read");
  });

  it("tells a key file holding no key from a wrong key", () => {
    expect(alertOf([key("empty")])).toBe("key file holds no key: no secret can be read");
  });

  it("counts the secrets a running reader needs, not those stored or read by nothing that runs", () => {
    expect(
      alertOf([
        key("ok"),
        secret("A", false, true),
        secret("B", false, true),
        secret("C", true, true),
        secret("D", false, false),
      ]),
    ).toBe("2 needed, not set");
  });

  it("says both a key trouble and the needed secrets", () => {
    expect(alertOf([key("missing"), secret("A", false, true)])).toBe(
      "key missing: no secret can be read · 1 needed, not set",
    );
  });

  it("says nothing when the key opens them and nothing is needed", () => {
    expect(alertOf([key("ok"), secret("A", true, true)])).toBeUndefined();
  });
});

describe("the merge section", () => {
  const rows = [
    row({
      control: { k: "number", min: 5 },
      id: "merge.ticket-ttl-minutes",
      label: "Minutes a land may go without progress",
      section: "Merge",
      value: "20",
    }),
    row({
      control: {
        k: "submenu",
        options: [
          { label: "On", value: "on" },
          { label: "Ask every time", value: "ask-every-time" },
        ],
      },
      id: "merge.admin",
      label: "Land past the base branch policy (skips code-owner review)",
      section: "Merge",
      value: "on",
    }),
  ];

  it("draws every merge row in order under no title and no fold: the section has no repository list", () => {
    expect(
      partsOf("Merge", rows).map((p) => [p.title, p.fold, p.shown.map((s) => s.row.id)]),
    ).toEqual([[null, false, ["merge.ticket-ttl-minutes", "merge.admin"]]]);
  });
});

describe("a section's parts", () => {
  const sealedWork = (name: string, scope: "perso" | "work"): SettingRow =>
    row({
      control: { k: "secret" },
      id: `secret.${scope}.${name}`,
      label: name,
      sealed: {
        hint: null,
        lastReadTs: null,
        refs: true,
        rotatedBy: null,
        rotatedTs: null,
        scope,
        scopeWide: [],
        setTs: null,
        stored: true,
        usedBy: [],
      },
      section: "Security",
      value: null,
    });

  it("folds the advanced rows last under Advanced, in the order they come", () => {
    const rows = [
      row({ advanced: true, id: "a.slow", label: "Slow", section: "Supervision" }),
      row({ id: "a.plain", label: "Plain", section: "Supervision" }),
      row({ advanced: true, id: "a.later", label: "Later", section: "Supervision" }),
    ];
    expect(
      partsOf("Supervision", rows).map((p) => [p.title, p.fold, p.shown.map((s) => s.row.id)]),
    ).toEqual([
      [null, false, ["a.plain"]],
      ["Advanced", true, ["a.slow", "a.later"]],
    ]);
  });

  it("puts each row under its part's heading in order of first appearance, the untitled rows first", () => {
    const rows = [
      row({ id: "r.voice", label: "V", part: "Voice", section: "Roles" }),
      row({ id: "r.access", label: "A", section: "Roles" }),
      row({ id: "r.task", label: "T", part: "Task prompts", section: "Roles" }),
      row({ id: "r.voice2", label: "V2", part: "Voice", section: "Roles" }),
    ];
    expect(
      partsOf("Roles", rows).map((p) => [p.title, p.fold, p.shown.map((s) => s.row.id)]),
    ).toEqual([
      [null, false, ["r.access"]],
      ["Voice", false, ["r.voice", "r.voice2"]],
      ["Task prompts", false, ["r.task"]],
    ]);
  });

  it("keeps the server's order of secrets, under their scope's name", () => {
    const rows = [sealedWork("B", "work"), sealedWork("A", "perso"), sealedWork("C", "work")];
    expect(
      partsOf("Security", rows).map((p) => [p.title, p.shown.map((s) => s.row.label)]),
    ).toEqual([
      ["Work", ["B", "C"]],
      ["Personal", ["A"]],
    ]);
  });
});

describe("the Reading pane", () => {
  it("is one of the personal panes, opened by its id", () => {
    expect(PERSONAL_IDS).toContain("reading");
    expect(paneIds([], false).has("reading")).toBe(true);
    expect(OWN_PANES.reading?.title).toBe("Reading");
  });

  it("heads the page with its title and its line", () => {
    const shown = paneHeading({
      current: "reading",
      found: null,
      said: "",
      searching: false,
      sections: [],
      typed: "",
    });
    expect(shown).toEqual({
      alert: undefined,
      heading: "Reading",
      lead: "How this browser sets the chat's text, the interface's, and what the message box proposes.",
    });
  });
});

describe("the heading of a section", () => {
  const data: Settings = {
    rows: [row({ id: "x", label: "x", section: "Models" })],
    sections: sectionMeta("Models", "Roles"),
  };
  const heading = (current: string) =>
    paneHeading({
      current,
      found: null,
      said: "",
      searching: false,
      sections: settingsSections(data),
      typed: "",
    });

  it("heads a section with the title and the line the server gave it", () => {
    expect(heading("models")).toMatchObject({
      heading: "Models and providers",
      lead: "Which model answers each kind of call.",
    });
    expect(heading("roles").heading).toBe("Roles: what each session starts with");
  });

  it("lands an old link to Task prompts, Voice or Prompts on Roles", () => {
    for (const old of ["task-prompts", "voice", "prompts"]) {
      expect(currentSectionId(old), old).toBe("roles");
    }
    expect(legacyTarget({ q: "voice", tab: "prompts" })).toEqual({ q: "voice", section: "roles" });
  });
});
