/**
 * The settings page's search across every tab: headings per tab, counts, the first match per tab, hidden rows.
 */

import type { SettingRow, SettingsTab } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { searchSettings } from "./search";

const TABS: SettingsTab[] = [
  { groups: ["Models", "Roles", "Capacity"], id: "sessions", label: "Agents", lead: "l" },
  { groups: ["Schedules"], id: "automation", label: "Automation", lead: "l" },
  { groups: ["Vigie", "Scouts"], id: "integrations", label: "Integrations", lead: "l" },
  { groups: ["Panel"], id: "panel", label: "Panel", lead: "l" },
];

const row = (
  o: Partial<SettingRow> & Pick<SettingRow, "id" | "section" | "label" | "tab">,
): SettingRow => ({
  applies: "live",
  changed: false,
  control: { k: "text" },
  note: "n",
  set: ["x"],
  source: "s",
  value: "",
  visible: true,
  ...o,
});

const ROWS = [
  row({
    id: "capacity.running",
    label: "Running tickets per agent",
    section: "Capacity",
    tab: "sessions",
  }),
  row({ id: "panel.interval", label: "Refresh interval (ms)", section: "Panel", tab: "panel" }),
  row({
    id: "scout.fetch-limit",
    label: "Messages per fetch",
    section: "Scouts",
    tab: "integrations",
  }),
];

describe("settings search", () => {
  it("finds a row on its own tab, under that tab's heading", () => {
    const r = searchSettings(TABS, ROWS, "interval");
    expect(r.total).toBe(1);
    expect(r.groups[0]?.label).toBe("Panel");
    expect(r.firstMatch.get("panel")).toBe("panel.interval");
    expect(r.order).toEqual(["panel"]);
  });

  it("gathers matches from several tabs, one heading each", () => {
    const r = searchSettings(TABS, ROWS, "per");
    expect(r.total).toBe(2);
    expect(r.groups).toHaveLength(2);
    expect([...r.order].sort()).toEqual(["integrations", "sessions"]);
    expect(r.counts.get("sessions")).toBe(1);
  });

  it("never matches a row its condition hides", () => {
    const rows = [
      row({
        control: { k: "switch" },
        id: "a",
        label: "Slack scout",
        section: "Scouts",
        tab: "integrations",
        value: "off",
      }),
      row({
        id: "b",
        label: "Slack calls",
        section: "Scouts",
        tab: "integrations",
        visible: false,
        when: { id: "a", is: "on" },
      }),
    ];
    expect(searchSettings(TABS, rows, "calls").total).toBe(0);
  });
});

describe("settings search ranking", () => {
  /** One row per label on the panel tab, its note the rest of what it says. */
  const rowsOf = (...rows: readonly (readonly [string, string])[]) =>
    rows.map(([label, note], i) =>
      row({ id: `r${i}`, label, note, section: "Panel", tab: "panel" }),
    );
  const labels = (rows: readonly SettingRow[], query: string) =>
    searchSettings(TABS, rows, query).groups.flatMap((g) => g.rows.map((r) => r.label));

  it("never matches a long word by its letters strewn across unrelated words", () => {
    const rows = rowsOf(
      ["Image Provider", "openrouter Preferred provider for image generation"],
      ["Block Images", "Prevent images from being sent to LLM providers"],
      [
        "Include Model in Prompt",
        "Surface the active model identifier in the system prompt so the agent knows which model it is",
      ],
      ["Service Tier", "openai-only Processing priority hint on supported providers"],
    );
    const found = labels(rows, "image provider");
    expect(found[0]).toBe("Image Provider");
    expect(found).toContain("Block Images");
    expect(found).not.toContain("Include Model in Prompt");
    expect(found).not.toContain("Service Tier");
  });

  it("matches a row by its words' initials", () => {
    const rows = rowsOf(["Ollama", ""], ["Kagi", ""], ["OpenCode Go", ""], ["Tavily", ""]);
    expect(labels(rows, "og")).toEqual(["OpenCode Go"]);
  });

  it("filters on CJK words, a row starting with them first", () => {
    const rows = rowsOf(["文件搜索", ""], ["搜索历史", ""], ["Settings", ""]);
    expect(labels(rows, "搜索")).toEqual(["搜索历史", "文件搜索"]);
  });
});
