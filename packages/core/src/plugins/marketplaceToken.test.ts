import type { SettingRow } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { NO_TOKEN, tokenChoices, tokenLabel, tokenValue } from "./marketplaceToken";

function secretRow(
  scope: "perso" | "work",
  name: string,
  stored: boolean,
  hint: string | null,
): SettingRow {
  return {
    applies: "live",
    changed: false,
    control: { k: "secret" },
    id: `secret.${scope}.${name}`,
    label: name,
    note: "",
    sealed: {
      hint,
      lastReadTs: null,
      refs: true,
      rotatedBy: null,
      rotatedTs: null,
      scope,
      scopeWide: [],
      setTs: stored ? 1 : null,
      stored,
      usedBy: [],
    },
    section: "Secrets",
    set: [],
    source: "s",
    tab: "security",
    value: null,
    visible: true,
  };
}

const rows: SettingRow[] = [
  { ...secretRow("perso", "X", true, null), id: "secret.key", sealed: undefined },
  secretRow("perso", "GH_MARKETPLACE_TOKEN", true, "1234"),
  secretRow("perso", "REFERENCED_ONLY", false, null),
  secretRow("work", "SHORT", true, null),
];

describe("tokenChoices", () => {
  it("offers no token, then each stored secret with its scope and last 4 characters, never an unset one", () => {
    expect(tokenChoices(rows, null)).toEqual([
      { label: "No token", secret: null, value: NO_TOKEN },
      {
        label: "Personal · GH_MARKETPLACE_TOKEN · …1234",
        secret: { name: "GH_MARKETPLACE_TOKEN", scope: "perso" },
        value: "perso/GH_MARKETPLACE_TOKEN",
      },
      { label: "Work · SHORT", secret: { name: "SHORT", scope: "work" }, value: "work/SHORT" },
    ]);
  });

  it("keeps the marketplace's own secret once it is unset, so the select still shows what it names", () => {
    const current = { hint: null, name: "GONE", scope: "work" as const, stored: false };
    const choices = tokenChoices(rows, current);
    expect(choices.at(-1)).toEqual({
      label: "Work · GONE · not set",
      secret: { name: "GONE", scope: "work" },
      value: "work/GONE",
    });
    expect(tokenChoices(rows, { ...current, name: "SHORT", stored: true })).toHaveLength(3);
  });
});

describe("tokenValue and tokenLabel", () => {
  it("name a secret by scope and name, and no secret as no token", () => {
    expect(tokenValue(null)).toBe(NO_TOKEN);
    expect(tokenValue({ name: "A", scope: "perso" })).toBe("perso/A");
    expect(tokenLabel({ hint: "abcd", name: "A", scope: "perso", stored: true })).toBe(
      "Personal · A · …abcd",
    );
  });
});
