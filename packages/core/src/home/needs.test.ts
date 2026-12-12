// @vitest-environment jsdom

import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { needsCount, needsLine, quickChoices, readNeeds } from "./needs";

const PANEL = snapshotOf(fixture);

describe("quickChoices", () => {
  it("offers a plain choice of two short options as one-tap answers, each with the reply it sends", () => {
    expect(quickChoices(fixture.asks[0]?.html ?? "")).toEqual([
      { data: { go: "yes" }, label: "Yes", lines: "- Ship it?: Yes" },
      { data: { go: "no" }, label: "No", lines: "- Ship it?: No" },
    ]);
  });

  it("sends the form's hidden fields with the choice, as the dialog would", () => {
    const html =
      '<form><input type="hidden" name="ticket" value="fix-login"><label><input type="radio" name="ok" value="approve"> Approve</label><label><input type="radio" name="ok" value="decline"> Decline</label></form>';
    expect(quickChoices(html)?.map((c) => c.data)).toEqual([
      { ok: "approve", ticket: "fix-login" },
      { ok: "decline", ticket: "fix-login" },
    ]);
  });

  it("leaves any other form to the dialog: a typed field, a second question, four options, a long label", () => {
    expect(quickChoices('<form><label>Why? <input name="why"></label></form>')).toBeNull();
    expect(
      quickChoices(
        '<form><label><input type="radio" name="a" value="1"> Yes</label><label><input type="radio" name="a" value="2"> No</label><label>Note <input name="n"></label></form>',
      ),
    ).toBeNull();
    const four = ["a", "b", "c", "d"]
      .map((v) => `<label><input type="radio" name="x" value="${v}"> ${v}</label>`)
      .join("");
    expect(quickChoices(`<form>${four}</form>`)).toBeNull();
    expect(
      quickChoices(
        '<form><label><input type="radio" name="a" value="1"> Merge it now and tell the reviewers afterwards</label><label><input type="radio" name="a" value="2"> No</label></form>',
      ),
    ).toBeNull();
  });
});

/** The fixture with Bob's pane gone: a session whose session stopped. */
const BOB_DOWN = snapshotOf({
  ...fixture,
  status: {
    ...fixture.status,
    sessions: fixture.status.sessions.map((a) =>
      a.name === "Bob" ? { ...a, pane_gone: true } : a,
    ),
  },
});

describe("readNeeds", () => {
  it("lists the open asks and the sessions stopped", () => {
    const needs = readNeeds(BOB_DOWN);
    expect(needs.asks.map((a) => a.session)).toEqual(["Ann"]);
    expect(needs.sessions.map((a) => [a.name, a.status])).toEqual([["Bob", "stopped"]]);
    expect(needsCount(needs)).toBe(2);
    expect(needsLine(needs, PANEL.vocab)).toBe("Bob stopped · 1 ask");
  });

  it("names who waits on the folded line, stopped first, past three as 'and N more'", () => {
    const session = (name: string) => ({
      name,
      reason: null,
      status: "stopped" as const,
      task: null,
    });
    const line = (names: readonly string[]) =>
      needsLine({ sessions: names.map(session), asks: [] }, PANEL.vocab);
    expect(line(["Ann", "Bob"])).toBe("Ann and Bob stopped");
    expect(line(["Ann", "Bob", "Dee", "Eve", "Fay"])).toBe("Ann, Bob and 3 more stopped");
    expect(needsLine({ sessions: [session("Ann")], asks: PANEL.asks }, PANEL.vocab)).toBe(
      "Ann stopped · 1 ask",
    );
  });

  it("puts the main session's asks first and leaves the main session out of the sessions", () => {
    const panel = snapshotOf({
      ...fixture,
      asks: [...fixture.asks, { ...fixture.asks[0], id: 2, session: "Lead" }],
    });
    expect(readNeeds(panel).asks.map((a) => a.session)).toEqual(["Lead", "Ann"]);
    expect(readNeeds(panel).sessions).toEqual([]);
  });

  it("counts nothing when nothing waits", () => {
    const quiet = snapshotOf({ ...fixture, asks: [] });
    expect(needsCount(readNeeds(quiet))).toBe(0);
  });
});
