// @vitest-environment jsdom
import type { AskJson, Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { NO_VOCAB } from "@overlord/api/vocab";
import { describe, expect, it } from "vitest";
import { itemCitation } from "../dashboard/items";
import { setLanguage } from "../i18n/language";
import { questionItems } from "./useQuestionItems";
import { askProse, questionAsks, questionsWaiting } from "./waiting";

const ask = (
  id: number,
  session: string,
  created: string | null,
  html = "<p>Go?</p>",
): AskJson => ({
  call: null,
  created,
  html,
  id,
  session,
});

const NOW = Date.parse("2027-01-15T10:00:00Z");

describe("askProse", () => {
  it("says the question's prose without the first field's label", () => {
    expect(
      askProse(
        '<form><p>Deploy it now?</p><fieldset><legend>Deploy</legend><label><input type="radio" name="g" value="y"> Yes</label><label><input type="radio" name="g" value="n"> No</label></fieldset></form>',
      ),
    ).toBe("Deploy it now?");
  });

  it("falls back to the first field's label for a form with no prose", () => {
    expect(askProse('<form><label>Key <input name="k"></label></form>')).toBe("Key");
  });
});

describe("questionAsks", () => {
  it("puts the main session's first, each group oldest first, an undated ask last", () => {
    const asks = [
      ask(1, "Ann", "2027-01-15T08:00:00Z"),
      ask(2, "Lead", "2027-01-15T09:00:00Z"),
      ask(3, "Lead", "2027-01-15T07:00:00Z"),
      ask(4, "Lead", null),
      ask(5, "Ann", "2027-01-15T06:00:00Z"),
    ];
    expect(questionAsks(asks, "Lead").map((a) => a.id)).toEqual([3, 2, 4, 5, 1]);
  });
});

describe("questionsWaiting", () => {
  const panel: Snapshot = snapshotOf({ ...fixture, asks: [ask(1, "Ann", "2027-01-15T08:00:00Z")] });

  it("counts asks with the vocabulary's word while only asks wait", () => {
    const waiting = questionsWaiting({ main: "Lead", nodes: [], panel, project: "/p", users: [] });
    expect(waiting.count).toBe(1);
    expect(waiting.label).toBe("ask");
  });

  it("says items once an approval waits too", () => {
    const approval = {
      argv: ["merge"],
      decided: null,
      id: 7,
      requested: "2027-01-15T08:30:00Z",
      requester: "Ann",
      requester_kind: "session",
      state: "pending",
      verb: "merge",
      why: "yes",
      workspace: "/p",
    } as const;
    const waiting = questionsWaiting({
      main: "Lead",
      nodes: [],
      panel,
      project: "/p",
      users: [approval],
    });
    expect(waiting.count).toBe(2);
    expect(waiting.label).toBe("items");
  });
});

describe("questionItems", () => {
  it("cites an ask as Q<id> with who asks and how long it has waited", () => {
    const panel = snapshotOf({
      ...fixture,
      asks: [ask(12, "Lead", "2027-01-15T08:00:00Z", "<form><p>Ship?</p></form>")],
    });
    const waiting = questionsWaiting({ main: "Lead", nodes: [], panel, project: "/p", users: [] });
    const [item] = questionItems(waiting, "Lead", panel.vocab ?? NO_VOCAB, NOW);
    expect(item).toMatchObject({ kind: "question", ref: "Q12", title: "Ship?" });
    expect(item?.facts).toEqual(["Lead asks", "waiting 2h"]);
  });

  it("shows its facts in the panel's language and quotes them to the session in English", () => {
    const panel = snapshotOf({
      ...fixture,
      asks: [ask(12, "Lead", "2027-01-15T08:00:00Z", "<form><p>Ship?</p></form>")],
    });
    const waiting = questionsWaiting({ main: "Lead", nodes: [], panel, project: "/p", users: [] });
    setLanguage("fr");
    try {
      const [item] = questionItems(waiting, "Lead", panel.vocab ?? NO_VOCAB, NOW);
      expect(item?.facts[0]).toBe("Lead demande");
      expect(item === undefined ? "" : itemCitation(item).excerpt).toBe(
        "Ship?\nLead asks\nwaiting 2h",
      );
    } finally {
      setLanguage("en");
    }
  });
});
