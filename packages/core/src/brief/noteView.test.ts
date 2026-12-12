import { describe, expect, it } from "vitest";
import { levelView, NOTES_SHOWN, noteExpiry, shortLink, shownRows } from "./noteView";

const NOW = Date.parse("2027-01-15T08:00:00Z");
const at = (ms: number) => new Date(NOW + ms).toISOString();
const HOUR = 3_600_000;

describe("noteView", () => {
  it("tones only critical and high, and gives every level its own number of bars", () => {
    expect(
      ["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE", "WARN"].map((l) => levelView(l).bars),
    ).toEqual([4, 3, 2, 1, 0, 0]);
    expect(levelView("CRITICAL").tone).toBe("danger");
    expect(levelView("HIGH").tone).toBe("warn");
    expect(levelView("MEDIUM").tone).toBe("quiet");
  });

  it("keeps an expiry quiet while far, plain inside a day, warn inside an hour and says expired once past", () => {
    expect(noteExpiry(null, NOW)).toBeNull();
    expect(noteExpiry(at(3 * 24 * HOUR), NOW)?.tone).toBe("quiet");
    expect(noteExpiry(at(5 * HOUR), NOW)).toMatchObject({ text: "in 5h", tone: "plain" });
    expect(noteExpiry(at(40 * 60_000), NOW)?.tone).toBe("soon");
    expect(noteExpiry(at(-HOUR), NOW)).toEqual({ text: "expired", tone: "expired" });
  });

  it("shortens a link to its host and last two parts, and leaves a non-URL as it is", () => {
    expect(shortLink("https://www.github.com/acme/acme-apps/pull/593")).toBe("github.com/pull/593");
    expect(shortLink("https://example.org/")).toBe("example.org");
    expect(shortLink("not a url")).toBe("not a url");
  });

  it("shows the first five rows until all are asked for", () => {
    const rows = Array.from({ length: 12 }, (_, i) => i);
    expect(shownRows(rows, false)).toHaveLength(NOTES_SHOWN);
    expect(shownRows(rows, true)).toHaveLength(12);
  });
});
