import type { Skill } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { ALL_SOURCES, BUILT_IN_SKILLS, shownSkills, switchedText, toSwitch } from "./skills";

const skills: Skill[] = [
  { description: "Ship a feature", enabled: true, name: "feature", source: "agent-skills" },
  { description: "Fix a bug", enabled: false, name: "bugfix", source: "agent-skills" },
  {
    description: "Installed with npx",
    enabled: true,
    name: "npx-only",
    source: "~/.agents/skills",
  },
  { description: "Fix lint", enabled: true, name: "lint-fix", source: null },
];

const names = (list: readonly Skill[]) => list.map((s) => s.name);

describe("the skills filter", () => {
  it("keeps the chosen source's skills, or the built-in ones", () => {
    expect(names(shownSkills(skills, ALL_SOURCES, ""))).toEqual(names(skills));
    expect(names(shownSkills(skills, "agent-skills", ""))).toEqual(["feature", "bugfix"]);
    expect(names(shownSkills(skills, "~/.agents/skills", ""))).toEqual(["npx-only"]);
    expect(names(shownSkills(skills, BUILT_IN_SKILLS, ""))).toEqual(["lint-fix"]);
  });

  it("matches every word against the name, description and source, whatever the case", () => {
    expect(names(shownSkills(skills, ALL_SOURCES, "FIX"))).toEqual(["bugfix", "lint-fix"]);
    expect(names(shownSkills(skills, ALL_SOURCES, "fix agent"))).toEqual(["bugfix"]);
    expect(names(shownSkills(skills, ALL_SOURCES, "npx agents"))).toEqual(["npx-only"]);
  });

  it("switches at once only the shown skills not yet that way", () => {
    expect(toSwitch(skills, false)).toEqual(["feature", "npx-only", "lint-fix"]);
    expect(toSwitch(skills, true)).toEqual(["bugfix"]);
    expect(toSwitch(shownSkills(skills, BUILT_IN_SKILLS, ""), true)).toEqual([]);
  });
});

describe("the announcement of a switch", () => {
  it("names one skill, or counts several", () => {
    expect(switchedText(["bugfix"], false)).toBe(
      "Turned off bugfix. Sessions started from now on do without it.",
    );
    expect(switchedText(["a", "b"], true)).toBe(
      "Turned on 2 skills. Sessions started from now on load them.",
    );
  });
});
