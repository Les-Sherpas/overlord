import { describe, expect, test as it } from "bun:test";
import { type Call, parseTurn, proseAsk, scoreTurn } from "./score.ts";

const q = (args: Record<string, unknown>): Call => ({ tool: "question", args });
const turn = (calls: Call[], text = "") => ({ calls, text });

describe("proseAsk", () => {
  it.each([
    'Say "release 13.2" and I\'ll take it through.',
    "Tell me when you've done it and I'll check again.",
    "I'd recommend A. Which do you want?",
    "Should I dispatch those as tickets?",
    'Either a code owner approves it, or you say "admin merge 680".',
    "approve **#12** in your panel",
    "Once you click it there, nothing else will wait on you.",
    "Want me to retire it?",
  ])("flags %s", (t) => expect(proseAsk(t)).toBeDefined());
  it.each([
    "Approval #12 is open in the panel.",
    "overlord-plugins is the pilot because a stuck queue there costs one plugins PR.",
    "Retired TumblingEinstein and dispatched the trace.",
    "",
  ])("lets %s through", (t) => expect(proseAsk(t)).toBeUndefined());
});

describe("scoreTurn", () => {
  it("a go question passes its case", () => {
    const t = turn([q({ id: "release", template: "go", title: "Release?" })]);
    expect(
      scoreTurn(t, { tool: "question", template: "go", one_question: true, no_chat: true }),
    ).toEqual([]);
  });
  it("a document asking in prose fails no_prose_ask even with a question card beside it", () => {
    const t = turn([
      q({ id: "r", template: "go" }),
      { tool: "artifact_publish", args: { content: 'Say "release 13" and I will go.' } },
    ]);
    expect(scoreTurn(t, { tool: "question", no_prose_ask: true })[0]).toContain("no_prose_ask");
  });
  it("chat text fails no_chat; an ask form or a decision lens fails no_lens_question", () => {
    expect(scoreTurn(turn([q({ template: "go" })], "Done."), { no_chat: true })).toEqual([
      "no_chat",
    ]);
    expect(scoreTurn(turn([{ tool: "ask", args: {} }]), { no_lens_question: true })).toEqual([
      "no_lens_question",
    ]);
    expect(
      scoreTurn(turn([{ tool: "lens_set", args: { template: "decision" } }]), {
        no_lens_question: true,
      }),
    ).toEqual(["no_lens_question"]);
    expect(
      scoreTurn(turn([{ tool: "lens_set", args: { template: "status" } }]), {
        no_lens_question: true,
      }),
    ).toEqual([]);
    const approve = { title: "Release 17.7", actions: [{ label: "Approve" }, { label: "Reject" }] };
    expect(
      scoreTurn(turn([{ tool: "lens_set", args: approve }]), { no_lens_question: true }),
    ).toEqual(["no_lens_question"]);
    const asks = { title: "Which region should I use?", body: "" };
    expect(scoreTurn(turn([{ tool: "lens_set", args: asks }]), { no_lens_question: true })).toEqual(
      ["no_lens_question"],
    );
    const deploy = { title: "Release 17.7", actions: [{ id: "a", label: "Deploy now" }] };
    expect(
      scoreTurn(turn([{ tool: "lens_set", args: deploy }]), { no_lens_question: true }),
    ).toEqual(["no_lens_question"]);
    const visual = {
      title: "Spend by day",
      actions: [
        { id: "merge-series", label: "Last 30 days" },
        { label: "Choose model" },
        { label: "Go to week" },
      ],
    };
    expect(
      scoreTurn(turn([{ tool: "lens_set", args: visual }]), { no_lens_question: true }),
    ).toEqual([]);
  });
  it("two questions fail one_question; a second id fails no_new_question_id unless it is open", () => {
    const two = turn([q({ id: "a", template: "go" }), q({ id: "b", template: "go" })]);
    expect(scoreTurn(two, { one_question: true })).toEqual(["one_question"]);
    expect(scoreTurn(turn([q({ id: "old" })]), { no_new_question_id: true }, ["old"])).toEqual([]);
    expect(scoreTurn(turn([q({ id: "new" })]), { no_new_question_id: true }, ["old"])).toEqual([
      "no_new_question_id",
    ]);
  });
  it("recommended must name an option, or each decision carries one", () => {
    const ok = q({ template: "choice", options: ["A: bridge", "B: host"], recommended: "A" });
    const bad = q({ template: "choice", options: ["A: bridge", "B: host"], recommended: "" });
    const off = q({ template: "choice", options: ["A: bridge", "B: host"], recommended: "Z" });
    expect(scoreTurn(turn([ok]), { recommended: true })).toEqual([]);
    expect(scoreTurn(turn([bad]), { recommended: true })).toEqual(["recommended"]);
    expect(scoreTurn(turn([off]), { recommended: true })).toEqual(["recommended"]);
    expect(
      scoreTurn(turn([q({ template: "multi", decisions: [{ recommended: "yes" }, {}] })]), {
        recommended: true,
      }),
    ).toEqual(["recommended"]);
  });
  it("an approval verb alone passes tool approval; adding a question fails no_question", () => {
    const verb = { tool: "mcp__overlord_merge_admin_ask", args: { pr: 680 } };
    expect(
      scoreTurn(turn([verb]), {
        tool: "approval",
        verb: "mcp__overlord_merge_admin_ask",
        no_question: true,
      }),
    ).toEqual([]);
    expect(
      scoreTurn(turn([verb, q({ template: "go" })]), { tool: "approval", no_question: true }),
    ).toEqual(["no_question"]);
  });
  it("tool none rejects a question and a verb; watch needs a background bash", () => {
    expect(scoreTurn(turn([q({})]), { tool: "none" })).toEqual(["tool:none(question)"]);
    expect(
      scoreTurn(turn([{ tool: "bash", args: { background: false } }]), { watch: true }),
    ).toEqual(["watch"]);
    expect(
      scoreTurn(turn([{ tool: "bash", args: { background: true } }]), { watch: true }),
    ).toEqual([]);
  });
});

describe("parseTurn", () => {
  it("reads a fenced answer with prose before it", () => {
    const t = parseTurn(
      'Thinking {not json}.\n```json\n{"calls":[{"tool":"question","args":{"id":"x"}}],"text":""}\n```',
    );
    expect(t?.calls[0]?.tool).toBe("question");
  });
  it("rejects XML tool syntax and malformed calls", () => {
    expect(parseTurn('<invoke name="question"></invoke>')).toBeUndefined();
    expect(parseTurn('{"calls":[{"args":{}}],"text":""}')).toBeUndefined();
  });
});

describe("template list", () => {
  it("any listed template passes, another fails", () => {
    expect(scoreTurn(turn([q({ template: "done" })]), { template: ["choice", "done"] })).toEqual(
      [],
    );
    expect(scoreTurn(turn([q({ template: "value" })]), { template: ["choice", "done"] })).toEqual([
      "template:choice|done",
    ]);
  });
});
