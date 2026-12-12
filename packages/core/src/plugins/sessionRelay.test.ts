import type { PluginSessionEvent } from "@overlord/api/client/types.gen";
import type { TranscriptEntry } from "@overlord/api/events";
import { setPlatform } from "@overlord/api/platform";
import { fakeEventStreams } from "@overlord/api/testing/fakeEventStream";
import { testPlatform } from "@overlord/api/testing/platform";
import { beforeEach, describe, expect, it } from "vitest";
import { entryV1, followSession } from "./sessionRelay";

function entry(over: Partial<TranscriptEntry> & Pick<TranscriptEntry, "role" | "text">) {
  return { at: 1_800_000_000_000, id: null, key: null, ts: null, ...over } as TranscriptEntry;
}

let streams = fakeEventStreams();
let relayed: PluginSessionEvent[] = [];

beforeEach(() => {
  streams = fakeEventStreams();
  relayed = [];
  setPlatform(testPlatform({ openEventStream: streams.openEventStream }));
});

const follow = () =>
  followSession({
    after: "c1",
    now: () => 1_800_000_000_000,
    post: (event) => relayed.push(event),
    project: "/w",
    session: "Lead",
  });

const entriesRelayed = () =>
  relayed.flatMap((event) =>
    event.type === "entry" ? [`${event.entry.role}:${event.entry.text}`] : [],
  );

/** An `agent` frame of the stream: the event's JSON under the id the stream gave it. */
const agent = (data: unknown, id: string) => streams.last().emit("agent", JSON.stringify(data), id);

const messageEnd = (messageId: string, message: Record<string, unknown>, id: string) =>
  agent({ message, messageId, type: "message_end" }, id);

describe("entryV1", () => {
  it("keeps what the contract shows of an entry: when, role, text, the tool, whether it failed and who sent it", () => {
    expect(
      entryV1(
        entry({
          call: { id: "c1", name: "read" },
          error: true,
          role: "result",
          text: "no such file",
        }),
      ),
    ).toEqual({
      at: 1_800_000_000_000,
      error: true,
      from: null,
      role: "result",
      text: "no such file",
      tool: "read",
    });
    expect(entryV1(entry({ from: "Ann", role: "irc", text: "done" }))).toMatchObject({
      error: false,
      from: "Ann",
      tool: null,
    });
  });
});

describe("followSession", () => {
  it("joins the session's stream after the cursor, and posts live, then a persisted entry the moment its frame arrives", () => {
    follow();
    const stream = streams.last();
    expect(stream.url).toContain("/api/sessions/Lead/events");
    expect(stream.url).toContain("after=c1");
    stream.open();
    stream.emit("entry", JSON.stringify(entry({ key: "user:1", role: "user", text: "hi" })), "7");
    expect(relayed.map((e) => e.type)).toEqual(["live", "entry"]);
    expect(relayed[0]).toEqual({ live: true, type: "live" });
    expect(entriesRelayed()).toEqual(["user:hi"]);
  });

  it("posts a message still being written only once it ends, its entries in order, and its persisted twin never again", () => {
    follow();
    const stream = streams.last();
    agent({ type: "agent_start" }, "1");
    agent(
      {
        message: { content: [{ text: "work", type: "text" }], role: "assistant", timestamp: 5 },
        messageId: "m1",
        type: "message_start",
      },
      "2",
    );
    expect(entriesRelayed()).toEqual([]);
    messageEnd(
      "m1",
      {
        content: [
          { thinking: "plan", type: "thinking" },
          { text: "reading it", type: "text" },
          { arguments: { path: "a.ts" }, id: "c1", name: "read", type: "toolCall" },
        ],
        role: "assistant",
        timestamp: 5,
      },
      "3",
    );
    expect(entriesRelayed()).toEqual(["thinking:plan", "assistant:reading it", "tool:read: a.ts"]);
    messageEnd(
      "m2",
      {
        content: [{ text: "no such file", type: "text" }],
        isError: true,
        role: "toolResult",
        timestamp: 6,
        toolCallId: "c1",
        toolName: "read",
      },
      "4",
    );
    expect(relayed.at(-1)).toMatchObject({
      entry: { error: true, role: "result", text: "no such file", tool: "read" },
      type: "entry",
    });
    stream.emit(
      "entry",
      JSON.stringify(entry({ key: "assistant:5", role: "assistant", text: "reading it" })),
      "9",
    );
    agent({ type: "agent_end" }, "10");
    expect(entriesRelayed()).toHaveLength(4);
  });

  it("says it is not live while the transport reconnects, and live again once it is back", () => {
    follow();
    const stream = streams.last();
    stream.open();
    stream.fail();
    stream.open();
    expect(relayed).toEqual([
      { live: true, type: "live" },
      { live: false, type: "live" },
      { live: true, type: "live" },
    ]);
  });

  it("ends once with a reset, and closes the stream, when overlordd resets it", () => {
    follow();
    const stream = streams.last();
    stream.emit("overlord", JSON.stringify({ reason: "overlordd restarted", type: "reset" }));
    stream.emit("entry", JSON.stringify(entry({ key: "user:2", role: "user", text: "late" })), "8");
    stream.fail(true);
    expect(relayed).toEqual([{ reason: "overlordd restarted", type: "reset" }]);
    expect(stream.closed).toBe(true);
  });

  it("ends with a reset when the transport gives up", () => {
    follow();
    streams.last().fail(true);
    expect(relayed).toEqual([{ reason: "the session's stream closed", type: "reset" }]);
    expect(streams.last().closed).toBe(true);
  });

  it("posts nothing more after close", () => {
    const joined = follow();
    const stream = streams.last();
    joined.close();
    stream.open();
    stream.emit("entry", JSON.stringify(entry({ key: "user:3", role: "user", text: "late" })), "9");
    stream.fail();
    expect(relayed).toEqual([]);
    expect(stream.closed).toBe(true);
  });
});
