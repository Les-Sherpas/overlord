import { describe, expect, it } from "vitest";
import { agentPid, ircSentOf } from "./irc";
import { peerOf, pidNames } from "./ircNames";

describe("an IRC peer's name", () => {
  const names = {
    pids: pidNames([
      { pid: 75372, session: "Lead" },
      { pid: null, session: "Bob" },
      { pid: 80111, session: "Ann" },
    ]),
    self: "Ann",
  };

  it("is the session whose running omp holds the pid, and `agent <pid>` for one the workspace does not know", () => {
    expect(peerOf(75372, names)).toBe("Lead");
    expect(peerOf(80111, names)).toBe("Ann");
    expect(peerOf(4242, names)).toBe("agent 4242");
    // A stopped session holds no pid: its last one may be another process's now.
    expect([...names.pids.values()]).not.toContain("Bob");
  });

  it("comes from an `agent://<pid>` address only: a subagent's, a peer list or a file is none", () => {
    expect(agentPid("agent://75372")).toBe(75372);
    expect(agentPid("agent://75372/SessionA")).toBeNull();
    expect(agentPid("agent://peers")).toBeNull();
    expect(agentPid("src/agent.ts")).toBeNull();
    expect(agentPid(undefined)).toBeNull();
  });
});

describe("a message a session sent over IRC", () => {
  it("is a `write` to an agent's address with words, from the call's own arguments", () => {
    expect(ircSentOf("write", { content: "Done.", path: "agent://75372" })).toEqual({
      pid: 75372,
      text: "Done.",
    });
  });

  it("is none for another tool, another path, a subagent, or no words", () => {
    expect(ircSentOf("edit", { content: "Done.", path: "agent://75372" })).toBeNull();
    expect(ircSentOf("write", { content: "Done.", path: "notes.md" })).toBeNull();
    expect(ircSentOf("write", { content: "Done.", path: "agent://75372/Sub" })).toBeNull();
    expect(ircSentOf("write", { content: "  ", path: "agent://75372" })).toBeNull();
    expect(ircSentOf("write", undefined)).toBeNull();
  });
});
