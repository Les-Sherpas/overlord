import { describe, expect, it } from "vitest";
import type { DashboardItem } from "../dashboard/items";
import { itemSuggestions } from "./suggestion";

const items: readonly DashboardItem[] = [
  { facts: ["2 blocked"], kind: "card", ref: "tasks", title: "Tasks" },
  { facts: ["asks since 5m"], kind: "question", ref: "Q7", title: "Ship the toolbar tonight?" },
  { facts: [], kind: "approval", ref: "A2", title: "Run a command" },
  { facts: [], kind: "question", ref: "Q8", title: "Tasks for the release?" },
];

describe("itemSuggestions", () => {
  it("groups the rows as questions, approvals, then cards", () => {
    expect(itemSuggestions(items, "").map((s) => [s.group, s.label])).toEqual([
      ["Questions", "%Q7"],
      ["Questions", "%Q8"],
      ["Approvals", "%A2"],
      ["Cards", "%tasks"],
    ]);
  });

  it("ranks by matchItems within a group and drops what does not match", () => {
    expect(itemSuggestions(items, "t").map((s) => s.label)).toEqual(["%Q7", "%Q8", "%tasks"]);
    expect(itemSuggestions(items, "tasks").map((s) => s.label)).toEqual(["%Q8", "%tasks"]);
  });

  it("shows the title and the first fact, and carries the item to cite", () => {
    const [row] = itemSuggestions(items, "Q7");
    expect(row?.detail).toBe("Ship the toolbar tonight? · asks since 5m");
    expect(row?.item).toBe(items[1]);
    expect(itemSuggestions(items, "A2")[0]?.detail).toBe("Run a command");
  });
});
