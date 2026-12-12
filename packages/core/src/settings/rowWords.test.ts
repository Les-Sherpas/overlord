import type { SettingRow } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { displayValue, plainRow, worded } from "./rows";

type Sealed = NonNullable<SettingRow["sealed"]>;

const sealed: Sealed = {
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
};

describe("a row as the owner reads it", () => {
  const row = (o: Partial<SettingRow> & Pick<SettingRow, "id">): SettingRow => ({
    applies: "live",
    changed: false,
    control: { k: "text" },
    label: o.id,
    note: "",
    section: "Vocabulary",
    source: "s",
    tab: "panel",
    value: "x",
    visible: true,
    ...o,
  });
  const submenu = row({
    control: {
      k: "submenu",
      options: [
        { label: "Merge commit", value: "merge" },
        { label: "Nothing", value: "" },
      ],
    },
    id: "merge.method",
    value: "merge",
  });

  it("names a role's term under Roles, its short form apart", () => {
    expect([
      plainRow(row({ id: "vocab.role.lead" })).label,
      plainRow(row({ id: "vocab.role.lead.short" })).label,
      plainRow(row({ id: "vocab.role.review-pool" })).label,
    ]).toEqual(["Roles · Lead", "Roles · Lead, short form", "Roles · Review pool"]);
  });

  it("names the other terms by their kind, a plain word under no kind", () => {
    expect([
      plainRow(row({ id: "vocab.state.live.pane-gone" })).label,
      plainRow(row({ id: "vocab.workspace" })).label,
    ]).toEqual(["Agent states · Pane gone", "workspace"]);
  });

  it("words a confirmed value as the row shows it: a switch's own word, an option's label, a dash for empty", () => {
    expect(worded(row({ control: { k: "switch" }, id: "merge.auto" }), "on")).toBe("on");
    expect(worded(submenu, "merge")).toBe("Merge commit");
    expect(worded(submenu, "squash")).toBe("squash");
    expect(worded(submenu, "")).toBe("Nothing");
    expect(worded(row({ id: "workspace.name" }), "")).toBe("—");
  });

  it("shows a sealed secret as set or unset, any other secret as hidden", () => {
    const secret = row({ id: "mimic.key", sealed, value: null });
    expect(displayValue(secret)).toBe("unset");
    expect(displayValue({ ...secret, value: "set" })).toBe("set");
    expect(displayValue(row({ id: "merge.github-token", secret: true }))).toBe("hidden");
    expect(displayValue(row({ id: "merge.github-token", value: null }))).toBe("hidden");
  });

  it("shows a prompt as overridden once changed, else as its default", () => {
    const prompt = row({ control: { k: "prompt" }, id: "prompt.scout" });
    expect(displayValue(prompt)).toBe("default");
    expect(displayValue({ ...prompt, changed: true })).toBe("overridden");
  });

  it("shows a switch as on or off, an option by its label, an empty value as a dash", () => {
    expect(displayValue(row({ control: { k: "switch" }, id: "merge.auto", value: "on" }))).toBe(
      "on",
    );
    expect(displayValue(row({ control: { k: "switch" }, id: "merge.auto", value: "off" }))).toBe(
      "off",
    );
    expect(displayValue(submenu)).toBe("Merge commit");
    expect(displayValue(row({ id: "workspace.name", value: "" }))).toBe("—");
  });
});
