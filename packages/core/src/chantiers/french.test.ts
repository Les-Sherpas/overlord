import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n/language";
import { countLine } from "../memory/rows";
import { pluginSettingsText } from "../plugins/settings.i18n";
import { listed, stoppedWhy } from "../workspace/alerts";
import { weekLabel } from "./weekly";

const PAGE = {
  backend: "local",
  docs: 10,
  query: "",
  reason: null,
  rerank: null,
  rows: [],
  total: 10,
  vector: null,
} as const;

describe("the dashboard, memory and alerts in French", () => {
  beforeEach(() => setLanguage("fr"));
  afterEach(() => setLanguage("en"));

  it("dates the weekly's days in French, at call time", () => {
    const week = { end: new Date(2026, 11, 16), start: new Date(2026, 11, 10) };
    expect(weekLabel(week)).toBe("jeu. 10 déc. – mer. 16 déc.");
    setLanguage("en");
    expect(weekLabel(week)).toBe("Thu 10 Dec – Wed 16 Dec");
  });

  it("lists names with « et » and agrees a stop with one or many", () => {
    expect(listed(["Gus", "Hal", "Ivy"])).toBe("Gus, Hal et Ivy");
    expect(stoppedWhy("ended", 1)).toContain("elle ne prend donc plus de travail");
    expect(stoppedWhy("ended", 2)).toContain("elles ne prennent donc plus de travail");
  });

  it("counts 0 and 1 in the singular, as French does", () => {
    expect(countLine({ ...PAGE, docs: 1, total: 1 }, 1)).toBe("1 ligne, les plus récentes d'abord");
    expect(countLine({ ...PAGE, query: "garde" }, 0)).toBe("0 résultat pour «\u202fgarde\u202f»");
    expect(countLine({ ...PAGE, query: "garde" }, 2)).toBe("2 résultats pour «\u202fgarde\u202f»");
    expect(pluginSettingsText("atMost", { n: 1 })).toBe("1 caractère au maximum.");
    expect(pluginSettingsText("atMost", { n: 12 })).toBe("12 caractères au maximum.");
  });
});
