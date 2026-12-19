import { afterEach, expect, test, vi } from "vitest";
import { agoPast, fullDateTime, LOCALE } from "./time";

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
    expect(fullDateTime(ms)).toBe(new Date(ms).toLocaleString(LOCALE));
  }
});

test("dates a past event ahead of this clock as now, never in the future", () => {
  const now = 100 * 86_400_000;
  expect(agoPast(now + 33 * 86_400_000, now)).toBe("0s ago");
  expect(agoPast(now - 12 * 60_000, now)).toBe("12m ago");
  expect(agoPast(null, now)).toBe("");
});
