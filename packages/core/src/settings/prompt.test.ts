import type { SettingRow } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { missingPlaceholders } from "./prompt";

type Prompt = NonNullable<SettingRow["prompt"]>;

const prompt = (o: Partial<Prompt> = {}): Prompt => ({
  defaultChanged: false,
  kind: "template",
  overridden: false,
  placeholders: [
    { name: "KEY", what: "the workspace's key" },
    { name: "LEAD", what: "the lead's name" },
  ],
  required: ["KEY", "LEAD"],
  setTs: null,
  words: ["t_lead"],
  ...o,
});

describe("a template's required placeholders", () => {
  it("are missing only when no tag reads them, whatever the filters or spacing", () => {
    const p = prompt();
    expect(missingPlaceholders(p, "{{KEY}} {{ LEAD | upcase }}")).toEqual([]);
    expect(missingPlaceholders(p, "{% if LEAD %}x{% endif %} {{ KEY }}")).toEqual([]);
    expect(missingPlaceholders(p, "KEY and LEAD in prose, {{ KEYS }}")).toEqual(["KEY", "LEAD"]);
  });

  it("bind nothing in a plain-text prompt", () => {
    expect(missingPlaceholders(prompt({ kind: "text" }), "no tags")).toEqual([]);
  });
});
