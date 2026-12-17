import type { ActionsDueView, AskJson, PinView } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { actionRows, askText, rankOf, SOON_S, unsnoozed } from "./rows";

/** 2026-12-10T12:00:00Z. */
const NOW = 1_796_904_000;
const iso = (ts: number) => new Date(ts * 1000).toISOString();

function pin(over: Partial<PinView> & Pick<PinView, "id" | "title">): PinView {
  return {
    cmd: null,
    created: iso(NOW - 3600),
    done: null,
    expires: null,
    kind: "note",
    level: "NONE",
    links: [],
    path: null,
    source: null,
    text: "",
    until: null,
    updated: null,
    ...over,
  };
}

const NO_DUE: ActionsDueView = {
  error: null,
  legacy: [],
  legacy_file: null,
  prs: [],
  read_ts: NOW,
  reading: false,
};

describe("rankOf", () => {
  it("puts money, production and minors first, whatever the deadline", () => {
    for (const text of [
      "Approve the refund for the Martin family",
      "URSSAF 8536 : exécuter le script",
      "MEP front avec #5602",
      "données de mineurs : relire",
      "Pricing V2 : --apply prod",
    ]) {
      expect(rankOf(text, null, NOW), text).toBe(0);
    }
    expect(rankOf("Relire le brief", null, NOW, { critical: true })).toBe(0);
  });

  it("ranks a deadline within three days, or past, above a blocked session, above the rest", () => {
    expect(rankOf("Relire", NOW + SOON_S, NOW)).toBe(1);
    expect(rankOf("Relire", NOW - 86_400, NOW)).toBe(1);
    expect(rankOf("Relire", NOW + SOON_S + 1, NOW)).toBe(3);
    expect(rankOf("Choisir le nom", null, NOW, { blocking: true })).toBe(2);
    expect(rankOf("Relire", null, NOW)).toBe(3);
  });

  it("sends a line already done to the bottom, even a critical one", () => {
    expect(rankOf("URSSAF : clore les brouillons", NOW, NOW, { done: true })).toBe(4);
  });
});

describe("askText", () => {
  it("reads an ask's HTML as one line", () => {
    expect(askText("<p>Merge <b>#12</b>&nbsp;now?</p>\n<p>Tom &amp; Jerry</p>")).toBe(
      "Merge #12 now? Tom & Jerry",
    );
  });
});

describe("actionRows", () => {
  const asks: AskJson[] = [
    { call: null, created: iso(NOW - 7200), html: "<p>Which name?</p>", id: 4, session: "Owl" },
  ];
  const due: ActionsDueView = {
    ...NO_DUE,
    legacy: [
      {
        created_ts: NOW - 86_400,
        deadline: "11/12",
        due_ts: NOW + 86_400,
        kind: "faire",
        link: "https://github.com/O/r/pull/1",
        link_state: "OPEN",
        note: "",
        probably_done: false,
        section: "",
        what: "Relire le texte",
      },
      {
        created_ts: NOW - 20 * 86_400,
        deadline: null,
        due_ts: null,
        kind: "faire",
        link: "https://github.com/O/r/pull/2",
        link_state: "MERGED",
        note: "",
        probably_done: true,
        section: "",
        what: "URSSAF : fusionner le correctif",
      },
    ],
    prs: [
      {
        account: "Labiche12",
        author: "anna",
        created_ts: NOW - 5 * 86_400,
        draft: false,
        number: 77,
        reasons: ["review", "assigned"],
        repo: "Les-Sherpas/sherpas-api",
        review_decision: null,
        title: "Fix the sidebar",
        updated_ts: NOW,
        url: "https://github.com/Les-Sherpas/sherpas-api/pull/77",
      },
    ],
  };

  it("lists the five sources in criticality order: due soon, blocked session, the rest, probably done last", () => {
    const pins = [
      pin({ id: "a", title: "Facture Stripe à valider" }),
      pin({ id: "b", source: "artifact:x1", title: "Pick a layout" }),
    ];
    const rows = actionRows(pins, asks, due, NOW);
    expect(rows.map((r) => [r.rank, r.source, r.what])).toEqual([
      [0, "pin", "Facture Stripe à valider"],
      [1, "legacy", "Relire le texte"],
      [2, "ask", "Which name?"],
      [3, "pr", "sherpas-api#77 Fix the sidebar"],
      [3, "lavish", "Pick a layout"],
      [4, "legacy", "URSSAF : fusionner le correctif"],
    ]);
  });

  it("orders inside a rank by the nearest deadline, then by who has waited longest", () => {
    const pins = [
      pin({ created: iso(NOW - 100), id: "new", title: "newer" }),
      pin({ created: iso(NOW - 9000), id: "old", title: "older" }),
    ];
    expect(actionRows(pins, [], undefined, NOW).map((r) => r.what)).toEqual(["older", "newer"]);
  });

  it("carries what a row's actions need: a pin's own record, an artifact, a session, a link", () => {
    const pins = [pin({ id: "k", links: ["https://slack.example/p"], title: "Reply to Anna" })];
    const [kept] = actionRows(pins, asks, due, NOW).filter((r) => r.source === "pin");
    expect(kept?.pin?.id).toBe("k");
    expect(kept?.href).toBe("https://slack.example/p");
    const ask = actionRows([], asks, undefined, NOW)[0];
    expect(ask?.session).toBe("Owl");
    const pr = actionRows([], [], due, NOW).find((r) => r.source === "pr");
    expect(pr?.why).toBe("your review is requested · assigned to you · by anna");
  });
});

describe("unsnoozed", () => {
  it("hides a row until its snooze ends", () => {
    const rows = actionRows(
      [pin({ id: "a", title: "one" }), pin({ id: "b", title: "two" })],
      [],
      undefined,
      NOW,
    );
    expect(unsnoozed(rows, { "pin:a": NOW + 10 }, NOW).map((r) => r.id)).toEqual(["pin:b"]);
    expect(unsnoozed(rows, { "pin:a": NOW - 1 }, NOW)).toHaveLength(2);
  });
});
