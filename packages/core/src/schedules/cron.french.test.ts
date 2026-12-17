import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n/language";
import { queueSummary } from "../processes/queue";
import { checkSchedule, describeSchedule, formatRun } from "./cron";

// Tue 2026-12-08 12:00 in Paris (UTC+1).
const NOW = Date.parse("2026-12-08T11:00:00Z");

describe("schedules and the queue in French", () => {
  beforeEach(() => setLanguage("fr"));
  afterEach(() => setLanguage("en"));

  it("words the builder's sentences with French day names, ordinals and lists", () => {
    expect(describeSchedule("0 9 * * 1,3,5")).toBe("Chaque lundi, mercredi et vendredi à 09:00");
    expect(describeSchedule("0 9 1 * *")).toBe("Le 1er de chaque mois à 09:00");
    expect(describeSchedule("0 9 22 * *")).toBe("Le 22 de chaque mois à 09:00");
    expect(describeSchedule("30 9 * * 1-5")).toBe("Du lundi au vendredi à 09:30");
  });

  it("asks cronstrue for French where the builder has no sentence", () => {
    expect(describeSchedule("0 9 * * mon")).toMatch(/lundi/u);
  });

  it("counts fields with French plural rules", () => {
    expect(checkSchedule("0 9 * * *; nope")).toContain("a 1 champ\u00a0:");
    expect(checkSchedule("* * * *")).toContain("a 4 champs\u00a0:");
  });

  it("names the run's day in French on a 24-hour clock", () => {
    expect(formatRun(Date.parse("2026-12-08T22:30:00Z"), NOW)).toBe("aujourd'hui 23:30");
    expect(formatRun(Date.parse("2026-12-08T23:30:00Z"), NOW)).toBe("demain 00:30");
    expect(formatRun(Date.parse("2026-12-11T03:17:00Z"), NOW)).toBe("ven. 11 déc., 04:17");
  });

  it("agrees the queue's counts in number, 0 and 1 singular", () => {
    const entry = (running: boolean, service: boolean, untrackedBy: string | null = null) => ({
      running,
      service,
      untrackedBy,
    });
    expect(queueSummary([entry(true, true), entry(true, false, "u")])).toBe(
      "0 en cours · 0 en attente · 1 service · 1 non compté",
    );
    expect(
      queueSummary([
        entry(true, true),
        entry(true, true),
        entry(true, false, "u"),
        entry(true, false, "v"),
      ]),
    ).toBe("0 en cours · 0 en attente · 2 services · 2 non comptés");
  });
});
