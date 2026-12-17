import { afterEach, expect, test, vi } from "vitest";
import { setLanguage } from "./i18n/language";
import {
  agoPast,
  DAY_MS,
  fullDateTime,
  HOUR_MS,
  MINUTE_MS,
  SECOND_MS,
  spanShort,
  WEEK_MS,
} from "./time";

afterEach(() => {
  vi.unstubAllGlobals();
});

test("loads in a browser without Intl.DurationFormat, so the page can say to change browsers", async () => {
  vi.stubGlobal("Intl", Object.assign(Object.create(Intl), { DurationFormat: undefined }));
  vi.resetModules();
  // A fresh load under the stubbed Intl: what this test exercises is the module's load itself.
  const time = await import("./time");
  expect(time.ago(0, 12 * 60_000)).toBe("12m ago");
});

test("writes an instant in full exactly as toLocaleString does", () => {
  for (const ms of [0, 1_800_000_000_000, 1_765_791_903_000]) {
    expect(fullDateTime(ms)).toBe(new Date(ms).toLocaleString("en"));
  }
});

test("writes dates and relative times in the panel's language, French in fr-FR formats", () => {
  setLanguage("fr");
  try {
    const ms = Date.UTC(2026, 11, 15, 9, 5, 3);
    expect(fullDateTime(ms)).toBe(new Date(ms).toLocaleString("fr-FR"));
    expect(agoPast(0, 12 * MINUTE_MS).replaceAll(/\s/gu, " ")).toBe("il y a 12 min");
    expect(spanShort(3 * HOUR_MS)).toBe("3h");
  } finally {
    setLanguage("en");
  }
  expect(agoPast(0, 12 * MINUTE_MS)).toBe("12m ago");
});

test("writes a span in its largest unit, in English", () => {
  expect([400, 40_000, 12 * 60_000, (3 * 60 + 59) * 60_000, 5 * 86_400_000].map(spanShort)).toEqual(
    ["0s", "40s", "12m", "3h", "5d"],
  );
});

test("dates a past event ahead of this clock as now, never in the future", () => {
  const now = 100 * 86_400_000;
  expect(agoPast(now + 33 * 86_400_000, now)).toBe("0s ago");
  expect(agoPast(now - 12 * 60_000, now)).toBe("12m ago");
  expect(agoPast(null, now)).toBe("");
});

test("the time units are the milliseconds every caller declared before", () => {
  expect([SECOND_MS, MINUTE_MS, HOUR_MS, DAY_MS, WEEK_MS]).toEqual([
    1000, 60_000, 3_600_000, 86_400_000, 604_800_000,
  ]);
});
