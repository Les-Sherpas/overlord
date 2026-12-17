import type { ChantiersView } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { dayMonthOn, doneOn, stepWords, weekly, weeklyMarkdown, weekOf } from "./weekly";

const at = (iso: string) => Date.parse(`${iso}T12:00:00`);
const day = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

function view(done: ChantiersView["done"], weekStart = "wednesday"): ChantiersView {
  return {
    chantiers: [
      {
        steps: [
          {
            line: "- [~] x",
            position: 0,
            state: "doing",
            text: "Rewrite the guide (créé 01/12) · en cours 10/12 [ticket:guide]",
            percent: 40,
          },
          { line: "- [ ] y", position: 1, state: "todo", text: "Not started" },
        ],
        title: "SEO",
      },
      { steps: [{ line: "- [ ] z", position: 0, state: "todo", text: "Later" }], title: "PBN" },
    ],
    configured: true,
    default_section: "To do",
    done,
    titles: ["SEO", "PBN"],
    week_start: weekStart,
  };
}

describe("weekOf", () => {
  it("runs from the Thursday after a Wednesday to the next Wednesday, that Wednesday included", () => {
    for (const today of ["2026-12-10", "2026-12-13", "2026-12-16"]) {
      const week = weekOf(at(today), "wednesday", 0);
      expect([day(week.start), day(week.end)], today).toEqual(["2026-12-10", "2026-12-16"]);
    }
    const thursday = weekOf(at("2026-12-17"), "wednesday", 0);
    expect([day(thursday.start), day(thursday.end)]).toEqual(["2026-12-17", "2026-12-23"]);
  });

  it("steps a week back or forward per offset, across the new year", () => {
    const back = weekOf(at("2027-01-06"), "wednesday", 1);
    expect([day(back.start), day(back.end)]).toEqual(["2026-12-24", "2026-12-30"]);
    const two = weekOf(at("2027-01-06"), "wednesday", 2);
    expect([day(two.start), day(two.end)]).toEqual(["2026-12-17", "2026-12-23"]);
  });

  it("follows the setting, and reads an unknown day as Wednesday", () => {
    const monday = weekOf(at("2026-12-16"), "monday", 0);
    expect([day(monday.start), day(monday.end)]).toEqual(["2026-12-15", "2026-12-21"]);
    expect(weekOf(at("2026-12-17"), "someday", 0)).toEqual(
      weekOf(at("2026-12-17"), "wednesday", 0),
    );
  });
});

describe("dayMonthOn", () => {
  it("takes the latest year where the day is not in the future", () => {
    expect(day(dayMonthOn(17, 12, at("2026-12-17")) as Date)).toBe("2026-12-17");
    expect(day(dayMonthOn(18, 12, at("2026-12-17")) as Date)).toBe("2025-12-18");
    expect(day(dayMonthOn(30, 12, at("2027-01-03")) as Date)).toBe("2026-12-30");
    expect(day(dayMonthOn(2, 1, at("2027-01-03")) as Date)).toBe("2027-01-02");
  });

  it("finds a 29 February in the last leap year, and no year for a day that does not exist", () => {
    expect(day(dayMonthOn(29, 2, at("2027-03-01")) as Date)).toBe("2024-02-29");
    expect(dayMonthOn(31, 2, at("2027-03-01"))).toBeNull();
    expect(dayMonthOn(1, 13, at("2027-03-01"))).toBeNull();
  });
});

describe("the weekly", () => {
  const done = [
    {
      steps: [
        "Publish the guide [ticket:guide] · fait 16/12",
        "Old step without a date",
        "Last week · fait 09/12",
        "Last year's · fait 17/12",
      ],
      title: "SEO",
    },
    { steps: ["Across the year · fait 30/12"], title: "PBN" },
  ];

  it("lists the doing steps and the steps done in the week, by chantier, without what the files track", () => {
    const report = weekly(view(done), at("2026-12-16"), 0);
    expect(report.doing).toEqual([{ steps: ["Rewrite the guide · 40%"], title: "SEO" }]);
    expect(report.done).toEqual([{ steps: ["Publish the guide"], title: "SEO" }]);
  });

  it("goes back a week, where only the done steps are known", () => {
    const report = weekly(view(done), at("2026-12-16"), 1);
    expect(report.current).toBe(false);
    expect(report.doing).toEqual([]);
    expect(report.done).toEqual([{ steps: ["Last week"], title: "SEO" }]);
  });

  it("dates a step done in late December in the old year when read in January", () => {
    const report = weekly(view(done), at("2027-01-06"), 1);
    expect(report.done).toEqual([{ steps: ["Across the year"], title: "PBN" }]);
  });

  it("copies as Markdown, a heading per block and per chantier", () => {
    expect(weeklyMarkdown(weekly(view(done), at("2026-12-16"), 0))).toBe(
      [
        "## Chantiers in progress",
        "",
        "### SEO",
        "- Rewrite the guide · 40%",
        "",
        "## Chantiers done this week (Thu 10 Dec – Wed 16 Dec)",
        "",
        "### SEO",
        "- Publish the guide",
        "",
      ].join("\n"),
    );
    expect(weeklyMarkdown(weekly(view([]), at("2026-12-16"), 1))).toBe(
      "## Chantiers done this week (Thu 3 Dec – Wed 9 Dec)\n\nNothing done this week.\n",
    );
  });
});

describe("step words", () => {
  it("reads the last done date and drops the tracking marks", () => {
    expect(day(doneOn("a · fait 01/12 · fait 03/12", at("2026-12-17")) as Date)).toBe("2026-12-03");
    expect(doneOn("no date", at("2026-12-17"))).toBeNull();
    expect(stepWords("Ship it [ticket:a-b] (créé 01/12) · en cours 02/12 · fait 03/12")).toBe(
      "Ship it",
    );
  });
});
