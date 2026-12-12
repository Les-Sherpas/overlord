import type { Followup } from "@overlord/api/client/types.gen";
import { COMMITMENT, followup, NO_EVENT } from "@overlord/api/testing/followups";
import { describe, expect, it } from "vitest";
import { changeLines, outcome, readEvent, repeatsTitle, when } from "./followups";

describe("an update's change lines", () => {
  it("name only the fields that change, before and after", () => {
    const current = readEvent({
      attendees: ["a@x"],
      location: "Room 1",
      start: "2026-12-03T10:00:00Z",
      title: "Dentist",
    });
    const lines = changeLines({ ...NO_EVENT, location: "Room 2" }, current);
    expect(lines).toEqual([{ after: "Room 2", before: "Room 1", label: "Where" }]);
  });

  it("move the time keeping the end the event has when the change names only the start", () => {
    const current = readEvent({ end: "2026-12-03T11:00:00Z", start: "2026-12-03T10:00:00Z" });
    const [line] = changeLines({ ...NO_EVENT, start: "2026-12-03T09:00:00Z" }, current);
    expect(line?.after).toBe(when({ end: "2026-12-03T11:00:00Z", start: "2026-12-03T09:00:00Z" }));
  });
});

describe("a done follow-up's outcome", () => {
  const done = (patch: Partial<Followup> & Pick<Followup, "kind">) =>
    followup({ state: "done", ...patch });

  it.each([
    [
      "an answer Yes sent",
      done({ answer: "yes", kind: "decision" }),
      "Answered Yes, sent to Bob Chen on Slack",
    ],
    [
      "an answer No sent",
      done({ answer: "no", kind: "decision" }),
      "Answered No, sent to Bob Chen on Slack",
    ],
    [
      "an answer copied",
      done({ answer: "yes", kind: "decision", result: { copied: true } }),
      "Answered Yes: copied for Slack, where overlord can't send",
    ],
    [
      "a commitment accepted",
      done({ ...COMMITMENT, answer: "yes", state: "done" }),
      "Accepted, sent to Bob Chen on Slack",
    ],
    [
      "a commitment refused",
      done({ ...COMMITMENT, answer: "no", state: "done" }),
      "Refused, sent to Bob Chen on Slack",
    ],
    [
      "a commitment taken on in the user's own reply",
      done({ ...COMMITMENT, result: { own: "m1" }, state: "done" }),
      "Taken on in your own reply",
    ],
    ["a done message sent", done({ kind: "done" }), "Told Bob Chen on Slack it's done"],
    [
      "a done message copied",
      done({ kind: "done", result: { copied: true } }),
      "Done message copied for Slack, where overlord can't send",
    ],
  ])("says %s", (_, f, text) => {
    expect(outcome(f)).toEqual({ link: null, text });
  });
});

describe("an update's change lines, field by field", () => {
  const current = readEvent({
    attendees: ["a@x"],
    description: "Bring the X-rays",
    title: "Dentist",
  });

  it.each([
    [{ title: "Orthodontist" }, { after: "Orthodontist", before: "Dentist", label: "Title" }],
    [{ attendees: ["a@x", "b@x"] }, { after: "a@x, b@x", before: "a@x", label: "Guests" }],
    [{ description: "Fasting" }, { after: "Fasting", before: "Bring the X-rays", label: "Notes" }],
  ])("a change naming only %o says that field", (change, line) => {
    expect(changeLines({ ...NO_EVENT, ...change }, current)).toEqual([line]);
  });

  it("says no before for an event not found yet", () => {
    expect(changeLines({ ...NO_EVENT, attendees: ["b@x"] }, null)).toEqual([
      { after: "b@x", before: null, label: "Guests" },
    ]);
  });
});

describe("a follow-up's ask against its todo's title", () => {
  it("repeats the title whatever its case, spacing or closing full stop", () => {
    expect(repeatsTitle("Buy  the mattress.", "buy the mattress")).toBe(true);
  });

  it("does not when it says more than the title", () => {
    expect(repeatsTitle("Buy the mattress for the guest room", "Buy the mattress")).toBe(false);
  });
});
