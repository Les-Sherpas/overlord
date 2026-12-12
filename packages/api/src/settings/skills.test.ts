import { describe, expect, it } from "vitest";
import type { Skills } from "../client/types.gen";
import { skillsWithEnabled } from "./skills";

const list: Skills = {
  skills: [
    { description: "", enabled: true, name: "a", source: "market" },
    { description: "", enabled: true, name: "b", source: "market" },
    { description: "", enabled: true, name: "built", source: null },
  ],
};

describe("the skills list once skills are turned on or off", () => {
  it("shows the skills changed, built-in ones included", () => {
    const off = skillsWithEnabled(list, ["a", "built"], false);
    expect(off.skills.map((s) => [s.name, s.enabled])).toEqual([
      ["a", false],
      ["b", true],
      ["built", false],
    ]);
    expect(skillsWithEnabled(off, ["a"], true).skills[0]?.enabled).toBe(true);
  });
});
