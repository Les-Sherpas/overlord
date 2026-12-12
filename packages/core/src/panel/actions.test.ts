import { describe, expect, it } from "vitest";
import { type Act, doneOf, pendingText, refusalText } from "./actions";

const run = () => Promise.resolve();

describe("panel action words", () => {
  it("names the action while it runs, by its pending words when set", () => {
    expect(pendingText({ label: "Paused", run })).toBe("Paused…");
    expect(pendingText({ label: "Paused", pending: "Pausing", run })).toBe("Pausing");
  });

  it("names what was refused before overlordd's reason when the action says", () => {
    expect(refusalText({ label: "Paused", run }, new Error("busy"))).toBe("busy");
    expect(refusalText({ failed: "pause x", label: "Paused", run }, new Error("busy"))).toBe(
      "Couldn't pause x: busy",
    );
  });

  it("offers an Undo that stays until dismissed unless the action bounds it, and reads a late outcome", () => {
    const undo: Act = { label: "Resumed", run };
    expect(doneOf({ label: "Paused", run })).toEqual({ label: "Paused" });
    expect(doneOf({ label: "Paused", run, undo })).toEqual({
      label: "Paused",
      undo: { act: undo, duration: Number.POSITIVE_INFINITY },
    });
    expect(doneOf({ label: "Paused", run, undo, undoFor: 5000 }).undo?.duration).toBe(5000);
    expect(doneOf({ label: "x", outcome: () => ({ label: "2 of 3 done" }), run, undo })).toEqual({
      label: "2 of 3 done",
    });
  });
});
