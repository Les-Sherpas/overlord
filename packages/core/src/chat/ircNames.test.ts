import { describe, expect, it } from "vitest";
import { agentAddress, ircSentOf } from "./irc";
import { peerOf, pidNames, recipientOf } from "./ircNames";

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

  it("of a message sent by name is that name, whatever session holds a pid", () => {
    expect(recipientOf({ name: "ReviewOverlord52" }, names)).toBe("ReviewOverlord52");
    expect(recipientOf({ pid: 75372 }, names)).toBe("Lead");
    expect(recipientOf({ pid: 4242 }, names)).toBe("agent 4242");
  });

  it("comes from an `agent://<pid>` or `agent://<name>` address: another omp's subagent, controls, the peer list or a file is none", () => {
    expect(agentAddress("agent://75372")).toEqual({ pid: 75372 });
    expect(agentAddress("agent://ReviewOverlord52")).toEqual({ name: "ReviewOverlord52" });
    expect(agentAddress("agent://Lead.Scout-2_b")).toEqual({ name: "Lead.Scout-2_b" });
    expect(agentAddress("agent://75372/SessionA")).toBeNull();
    expect(agentAddress("agent://Lead/model")).toBeNull();
    expect(agentAddress("agent://Lead?progress")).toBeNull();
    expect(agentAddress("agent://peers")).toBeNull();
    expect(agentAddress("agent://9a")).toBeNull();
    expect(agentAddress("agent://")).toBeNull();
    expect(agentAddress("src/agent.ts")).toBeNull();
    expect(agentAddress(undefined)).toBeNull();
  });
});

describe("a message a session sent over IRC", () => {
  it("is a `write` to an agent's address with words, from the call's own arguments", () => {
    expect(ircSentOf("write", { content: "Done.", path: "agent://75372" })).toEqual({
      pid: 75372,
      text: "Done.",
    });
  });

  it("is a `write` to an agent's name with words, the name as the sender wrote it", () => {
    expect(
      ircSentOf("write", { content: "Review #58.", path: "agent://ReviewOverlord52" }),
    ).toEqual({
      name: "ReviewOverlord52",
      text: "Review #58.",
    });
  });

  it("is none for another tool, another path, a subagent, or no words", () => {
    expect(ircSentOf("edit", { content: "Done.", path: "agent://75372" })).toBeNull();
    expect(ircSentOf("write", { content: "Done.", path: "notes.md" })).toBeNull();
    expect(ircSentOf("write", { content: "Done.", path: "agent://75372/Sub" })).toBeNull();
    expect(ircSentOf("write", { content: "  ", path: "agent://75372" })).toBeNull();
    expect(ircSentOf("write", { content: "  ", path: "agent://Lead" })).toBeNull();
    expect(ircSentOf("write", undefined)).toBeNull();
  });
});
