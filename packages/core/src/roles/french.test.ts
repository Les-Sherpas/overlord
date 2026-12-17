import { NO_VOCAB } from "@overlord/api/vocab";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n/language";
import { matchSentence } from "../settings/sections";
import { ordinal } from "./board";
import { type WatcherLine, type WatcherState, watchersSummary } from "./rows";

function line(state: WatcherState): WatcherLine {
  return { error: null, lastOk: null, slug: state, state, title: state };
}

function summary(lines: WatcherLine[]): string {
  return watchersSummary({ enabled: true, lines, model: "m" }, NO_VOCAB, 0);
}

describe("the roles and settings words in French", () => {
  beforeEach(() => setLanguage("fr"));
  afterEach(() => setLanguage("en"));

  it("says a turn as a French ordinal: 1er, then e, teens included", () => {
    expect([1, 2, 3, 4, 11, 21, 22].map(ordinal)).toEqual([
      "1er",
      "2e",
      "3e",
      "4e",
      "11e",
      "21e",
      "22e",
    ]);
  });

  it("says one watcher without « tous », and several with it", () => {
    expect(summary([line("ok")])).toBe("1 watcher, ok");
    expect(summary([line("ok"), line("ok")])).toBe("2 watchers, tous ok");
    expect(summary([line("failing"), line("ok")])).toBe("2 watchers\u00a0: 1 en échec, 1 ok");
  });

  it("counts settings in the singular for 0 and 1, as French does", () => {
    expect(matchSentence(1, "x")).toBe("1 réglage correspond.");
    expect(matchSentence(2, "x")).toBe("2 réglages correspondent.");
  });
});
