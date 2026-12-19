import { describe, expect, it } from "vitest";
import { zBlastRadiusV1, zPartChangeV1 } from "./client/zod.gen";

/** What the generated validators take of overlordd's real answers: the sdk checks every response with them. */
/** The Prompts API (Settings → Roles): its answers and its tagged unions, as overlordd's in-process tests see them. */
describe("the prompts contract", () => {
  const confirm = { revision: 0, roles: ["worker", "orchestrator"] };

  it("takes a preview's blast radius with the confirm its write restates", () => {
    const answer = {
      confirm,
      roles: [
        {
          role: "worker",
          ruleDiff: { added: ["house-style"], changed: [], removed: [] },
          textDiff: "--- before\n+++ after\n@@ -1 +1,2 @@\n+Write short.\n",
        },
      ],
      sessions: {
        toldNow: ["Ann"],
        nextDispatch: ["Bob"],
        nextStart: ["Ann", "Bob"],
        paneGone: [],
      },
      problems: [{ kind: "danglingRef", role: "worker", detail: "part `merge` cites rule `gate`" }],
    };
    expect(zBlastRadiusV1.parse(answer)).toEqual(answer);
    expect(
      zBlastRadiusV1.safeParse({ ...answer, problems: [{ ...answer.problems[0], kind: "nope" }] })
        .success,
    ).toBe(false);
  });

  it("checks a change to preview by its op", () => {
    expect(zPartChangeV1.safeParse({ op: "fork", role: "worker" }).success).toBe(true);
    expect(zPartChangeV1.safeParse({ op: "editRule", rule: "gate", active: false }).success).toBe(
      true,
    );
    expect(zPartChangeV1.safeParse({ op: "fork", role: "janitor" }).success).toBe(false);
    expect(zPartChangeV1.safeParse({ op: "rename", to: "x" }).success).toBe(false);
  });
});
