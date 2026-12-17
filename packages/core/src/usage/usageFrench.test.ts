import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n/language";
import { type ForecastAccount, projectForecast } from "./forecast";
import { forecastAt, forecastReadout } from "./forecastReading";
import { countdown } from "./mimic-status";

const NOW = 1_795_687_200_000;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

function account(label: string): ForecastAccount {
  return { label, resetsAt: NOW + DAY, weight: 1 };
}

function refillAt(used: number, labels: string[]): string | null {
  const forecast = projectForecast({
    accounts: labels.map(account),
    now: NOW,
    pace: 0,
    usedPct: used,
  });
  return forecastReadout(forecast, forecastAt(forecast, NOW + DAY), "fr-FR", "UTC").refill;
}

describe("the usage words in French", () => {
  beforeEach(() => setLanguage("fr"));
  afterEach(() => setLanguage("en"));

  it("agrees the refill verb with how many accounts refill", () => {
    expect(refillAt(90, ["A"])).toBe("A se recharge de +90\u00a0%");
    expect(refillAt(90, ["A", "B"])).toBe("A et B se rechargent de +90\u00a0%");
    expect(refillAt(90, ["A", "B", "C"])).toBe("3 comptes se rechargent de +90\u00a0%");
    expect(refillAt(0, ["A"])).toBe("A se recharge (réserve déjà pleine)");
  });

  it("spaces the countdown's units", () => {
    expect(countdown(30_000)).toBe("<1 min");
    expect(countdown(26 * HOUR + 5 * 60_000)).toBe("1 j 2 h");
  });
});
