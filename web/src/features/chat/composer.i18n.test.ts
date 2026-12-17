import { setLanguage } from "@overlord/core/i18n/language";
import { afterEach, describe, expect, it } from "vitest";
import { composerText } from "./composer.i18n";

afterEach(() => setLanguage("en"));

describe("the composer's French", () => {
  it("counts one excerpt for 0 and 1, many from 2", () => {
    setLanguage("fr");
    expect([0, 1, 2].map((n) => composerText("citesLine", { n, words: "x" }))).toEqual([
      "(cite 0 extrait) x",
      "(cite 1 extrait) x",
      "(cite 2 extraits) x",
    ]);
  });

  it("agrees the steering count with its verb", () => {
    setLanguage("fr");
    expect([1, 3].map((n) => composerText("steeringReach", { n }))).toEqual([
      "1 de ces messages atteint le tour à sa prochaine étape",
      "3 de ces messages atteignent le tour à sa prochaine étape",
    ]);
  });
});
