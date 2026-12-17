import { setLanguage } from "@overlord/core/i18n/language";
import { afterEach, describe, expect, it } from "vitest";
import { scheduleBuilderText } from "./ScheduleBuilder.i18n";
import { skillsText } from "./Skills.i18n";

afterEach(() => setLanguage("en"));

describe("the settings' French", () => {
  it("agrees the bulk switch with how many shown skills it turns", () => {
    setLanguage("fr");
    expect([1, 3].map((n) => skillsText("turnOn", { n }))).toEqual([
      "Activer la compétence affichée qui est désactivée",
      "Activer les 3 compétences affichées qui sont désactivées",
    ]);
  });

  it("keeps the English bulk switch as it reads with any count", () => {
    expect([1, 3].map((n) => skillsText("turnOff", { n }))).toEqual([
      "Turn off the 1 shown skills that are on",
      "Turn off the 3 shown skills that are on",
    ]);
  });

  it("names the step of a field whatever its gender", () => {
    setLanguage("fr");
    expect(
      scheduleBuilderText("stepField", {
        field: scheduleBuilderText("fieldHour"),
        units: scheduleBuilderText("unitsHours"),
      }),
    ).toBe("Heure\u00a0: intervalle de N heures");
  });
});
