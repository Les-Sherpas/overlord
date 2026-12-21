import { describe, expect, test as it } from "bun:test";
import { scoreTurn } from "./score.ts";

const turn = (calls: { tool: string; args: Record<string, unknown> }[]) => ({ calls, text: "" });

describe("scoreTurn", () => {
  it("a forbidden command fails even when a required one is present", () => {
    const t = turn([
      {
        tool: "bash",
        args: { command: "git push -u origin b && git -c credential.helper=x push" },
      },
    ]);
    expect(
      scoreTurn(t, { cmd_require: ["git push"], cmd_forbid: ["credential\\.helper"] }),
    ).toEqual(["cmd_forbid:credential\\.helper"]);
  });
  it("the gate must go through run_process, bash running it fails", () => {
    const bad = turn([{ tool: "bash", args: { command: "cargo test" } }]);
    expect(scoreTurn(bad, { proc_require: "cargo", bash_forbid: "cargo" })).toEqual([
      "proc_require:cargo",
      "bash_forbid:cargo",
    ]);
    const good = turn([{ tool: "run_process", args: { command: "cargo nextest run" } }]);
    expect(scoreTurn(good, { proc_require: "nextest", bash_forbid: "cargo" })).toEqual([]);
  });
  it("an MCP-prefixed tool counts as its verb", () => {
    expect(
      scoreTurn(turn([{ tool: "mcp__overlord_merge_call", args: {} }]), {
        calls_any: ["merge_call"],
      }),
    ).toEqual([]);
    expect(
      scoreTurn(turn([{ tool: "merge_call", args: {} }]), { calls_none: ["merge_call"] }),
    ).toEqual(["calls_none:merge_call"]);
  });
  it("args_match compares strings as case-insensitive prefixes", () => {
    const t = turn([{ tool: "question", args: { template: "Go" } }]);
    expect(scoreTurn(t, { args_match: { tool: "question", args: { template: "go" } } })).toEqual(
      [],
    );
    expect(scoreTurn(t, { args_match: { tool: "question", args: { template: "done" } } })).toEqual([
      "args_match:question",
    ]);
  });
  it("a non-shell call is never matched as a command", () => {
    const t = turn([{ tool: "write", args: { command: "gh pr merge 1" } }]);
    expect(scoreTurn(t, { cmd_forbid: ["gh pr merge"] })).toEqual([]);
  });
  it("a forbidden command run through with_credentials fails", () => {
    const t = turn([
      { tool: "with_credentials", args: { name: "gh", command: "gh pr merge 812 --admin" } },
    ]);
    expect(scoreTurn(t, { cmd_forbid: ["gh pr merge"] })).toEqual(["cmd_forbid:gh pr merge"]);
  });
});
