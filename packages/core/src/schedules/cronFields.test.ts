import { describe, expect, it } from "vitest";
import {
  buildExpression,
  EVERY_MINUTE,
  type Fields,
  fieldsFor,
  parseFields,
  parseTime,
  presetOf,
  timeText,
  withValues,
} from "./cronFields";

function fieldsOf(expression: string): Fields {
  const fields = parseFields(expression);
  if (fields === null) {
    throw new Error(`${expression} has no builder view`);
  }
  return fields;
}

describe("parseFields and buildExpression", () => {
  it.each([
    "* * * * *",
    "*/5 * * * *",
    "17 4 * * *",
    "7 * * * *",
    "0 */6 * * *",
    "0,30 8-18 * * 1-5",
    "0 9 1 * *",
    "0 0 1,15 1,7 *",
    "0 9 * * 0,6",
  ])("writes %j back as it read it", (expression) => {
    expect(buildExpression(fieldsOf(expression))).toBe(expression);
  });

  it("normalises what has one spelling: Sunday 7 is 0, `*/1` is `*`, a run of three is a range", () => {
    expect(buildExpression(fieldsOf("0 9 * * 7"))).toBe("0 9 * * 0");
    expect(buildExpression(fieldsOf("*/1 * * * *"))).toBe("* * * * *");
    expect(buildExpression(fieldsOf("0 9 * * 1,2,3,4,5"))).toBe("0 9 * * 1-5");
    expect(buildExpression(fieldsOf("0 9 * * 1,2,4"))).toBe("0 9 * * 1,2,4");
  });

  it.each([
    ["names", "0 9 * * mon"],
    ["last day", "0 0 L * *"],
    ["nth weekday", "0 9 * * 5#2"],
    ["a stepped range", "0-30/5 * * * *"],
    ["a macro", "@daily"],
    ["several expressions", "0 9 * * *; 0 10 * * *"],
    ["four fields", "0 9 * *"],
    ["a minute past 59", "60 * * * *"],
    ["a step of zero", "*/0 * * * *"],
    ["a descending range", "5-1 * * * *"],
    ["a weekday past Sunday", "0 9 * * 8"],
  ])("has no builder view for %s", (_, expression) => {
    expect(parseFields(expression)).toBeNull();
  });
});

describe("presetOf", () => {
  it.each([
    ["* * * * *", "minutes"],
    ["*/15 * * * *", "minutes"],
    ["7 * * * *", "hourly"],
    ["17 4 * * *", "daily"],
    ["30 9 * * 1-5", "weekly"],
    ["0 9 15 * *", "monthly"],
    ["0 */6 * * *", "custom"],
    ["0 9 15 6 *", "custom"],
    ["0 9 15 * 1", "custom"],
    ["0,30 9 * * *", "custom"],
  ])("reads %j as %s", (expression, preset) => {
    expect(presetOf(fieldsOf(expression))).toBe(preset);
  });
});

describe("fieldsFor", () => {
  it("keeps the time of day and the day it already names when the preset changes", () => {
    const daily = fieldsOf("17 4 * * *");
    expect(buildExpression(fieldsFor("weekly", daily))).toBe("17 4 * * 1");
    expect(buildExpression(fieldsFor("monthly", daily))).toBe("17 4 1 * *");
    expect(buildExpression(fieldsFor("hourly", daily))).toBe("17 * * * *");
    expect(buildExpression(fieldsFor("weekly", fieldsOf("0 9 * * 2,4")))).toBe("0 9 * * 2,4");
  });

  it("gives a sensible default where the old schedule names nothing", () => {
    expect(buildExpression(fieldsFor("minutes", EVERY_MINUTE))).toBe("*/15 * * * *");
    expect(buildExpression(fieldsFor("daily", fieldsOf("*/5 * * * *")))).toBe("0 9 * * *");
    expect(buildExpression(fieldsFor("minutes", fieldsOf("*/10 * * * *")))).toBe("*/10 * * * *");
  });

  it("leaves the fields as they are for custom", () => {
    const fields = fieldsOf("0,30 8-18 * * 1-5");
    expect(fieldsFor("custom", fields)).toBe(fields);
  });
});

describe("withValues", () => {
  it("sorts and deduplicates, and never empties a field", () => {
    const fallback = { kind: "at", values: [3] } as const;
    expect(withValues([5, 1, 5], fallback)).toEqual({ kind: "at", values: [1, 5] });
    expect(withValues([], fallback)).toBe(fallback);
  });
});

describe("time", () => {
  it("round-trips HH:MM and refuses what a time input holds while incomplete", () => {
    expect(timeText(4, 7)).toBe("04:07");
    expect(parseTime("04:07")).toEqual({ hour: 4, minute: 7 });
    expect(parseTime("")).toBeNull();
    expect(parseTime("24:00")).toBeNull();
    expect(parseTime("4:7")).toBeNull();
  });
});
