import { NO_VOCAB } from "@overlord/api/vocab";
import { describe, expect, it } from "vitest";
import { mainState } from "./mainState";

const MAIN = { main: true, running: true, session: "Ada", working: false };

describe("the main session's home block state", () => {
  it("says it is reading before the sessions are read, and none yet with no main session", () => {
    expect(mainState(undefined, NO_VOCAB, 0)).toEqual({
      asks: 0,
      name: null,
      state: "Reading…",
      tone: "idle",
    });
    expect(mainState([{ ...MAIN, main: false }], NO_VOCAB, 0)).toMatchObject({
      name: null,
      state: "None yet",
    });
  });

  it("names the main session's process and turn: not running, working, idle; and carries its asks", () => {
    expect(mainState([{ ...MAIN, running: false }], NO_VOCAB, 2)).toEqual({
      asks: 2,
      name: "Ada",
      state: "Not running",
      tone: "down",
    });
    expect(mainState([{ ...MAIN, working: true }], NO_VOCAB, 0)).toMatchObject({
      state: "Working",
      tone: "working",
    });
    expect(mainState([MAIN], NO_VOCAB, 0)).toMatchObject({ state: "Idle", tone: "idle" });
  });
});
