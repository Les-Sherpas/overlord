import type { AgentEvent, SessionEventFrame, TranscriptEntry } from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import {
  begin,
  carry,
  claim,
  dismiss,
  EMPTY,
  echoes,
  type Outbox,
  queuedImages,
  retry,
  type Sent,
  sentOf,
  settle,
} from "./outbox";

const AT = 1_700_000_000_000;

function agent(data: AgentEvent): SessionEventFrame {
  return { data, event: "agent", id: "1.1" };
}

/** The agent streaming the user's message `text`, as `message_start` carries it. */
function said(text: string, timestamp: number): SessionEventFrame {
  return agent({
    message: { content: [{ text, type: "text" }], role: "user", timestamp },
    messageId: `msg-${timestamp}`,
    type: "message_start",
  });
}

/** The same message persisted, as its `entry` frame carries it. */
function persisted(text: string, timestamp: number): SessionEventFrame {
  const entry: TranscriptEntry = {
    at: timestamp,
    id: null,
    key: `user:${timestamp}`,
    role: "user",
    text,
    ts: null,
  };
  return { data: entry, event: "entry", id: `7.${timestamp}` };
}

function sends(...bodies: Parameters<typeof sentOf>[1][]): Outbox {
  return bodies.reduce((box, body, i) => begin(box, sentOf(`s${i}`, body, AT + i)), EMPTY);
}

const texts = (box: Outbox) => box.sent.map((s) => s.entry.text);

describe("a send", () => {
  it("is drawn as the user's words at once, a skill as the words typed after it, with its pictures", () => {
    const image = { data: "AAAA", mimeType: "image/png", type: "image" } as const;
    const one = sentOf("a", { images: [image], message: "  look  " }, AT);
    expect(one.entry).toMatchObject({
      at: AT,
      images: [{ data: "AAAA" }],
      role: "user",
      text: "look",
    });
    expect(one.status).toBe("sending");
    const skill = sentOf("b", { message: "/skill:do ship it" }, AT).entry;
    expect([skill.skill, skill.text]).toEqual(["do", "/skill:do ship it"]);
  });

  it("waits in the queue the prompt asked for, or in the transcript when it starts a turn", () => {
    const bodies = [
      { message: "x", streamingBehavior: "steer" },
      { message: "x", streamingBehavior: "followUp" },
      { message: "x" },
    ] as const;
    const queues = bodies.map((body) => sentOf("a", body, AT).queue);
    expect(queues).toEqual(["steering", "followUp", null]);
  });

  it("is drawn only when the agent shows it back: a plain message or a skill, not its own command", () => {
    expect([echoes("hello"), echoes("/skill:do x"), echoes("/handoff now")]).toEqual([
      true,
      true,
      false,
    ]);
  });
});

describe("the agent's echo", () => {
  it("ends the send whether it streams first or arrives persisted, leaving no duplicate", () => {
    let box = sends({ message: "hello" });
    box = claim(box, said("hello", AT + 5));
    expect(texts(box)).toEqual([]);
    box = claim(box, persisted("hello", AT + 5));
    expect(texts(box)).toEqual([]);
    expect(box.claimed.has(`user:${AT + 5}`)).toBe(true);
  });

  it("answers one send for each message: a second 'ok' is not taken by the echo of the first", () => {
    let box = sends({ message: "ok" }, { message: "ok" });
    box = claim(box, said("ok", AT + 5));
    expect(box.sent.map((s) => s.cid)).toEqual(["s1"]);
    // The first message persisted: the key was claimed already, so the second send stays until its own.
    box = claim(box, persisted("ok", AT + 5));
    expect(box.sent.map((s) => s.cid)).toEqual(["s1"]);
    box = claim(box, said("ok", AT + 9));
    expect(texts(box)).toEqual([]);
  });

  it("matches a skill by what was typed after it", () => {
    const box = sends({ message: "/skill:do ship it" });
    const echo = agent({
      message: {
        content: "[skill text]",
        customType: "skill-prompt",
        details: { args: "ship it", name: "do", prompt: "/skill:do ship it" },
        display: true,
        role: "custom",
        timestamp: AT + 5,
      },
      messageId: "msg-5",
      type: "message_start",
    });
    expect(texts(claim(box, echo))).toEqual([]);
  });

  it("matches a skill named inside the message as the agent reads it: the words around it, the skill's name", () => {
    const image = { data: "AAAA", mimeType: "image/png", type: "image" } as const;
    const message =
      'Use /skill:impeccable  to improve this screen.\nI want a CRON editor, see if there are "off the shelf" libraries.';
    const args =
      'Use to improve this screen.\nI want a CRON editor, see if there are "off the shelf" libraries.';
    const box = sends({ images: [image], message });
    expect(box.sent[0]?.entry).toMatchObject({ skill: "impeccable", text: message });
    const echo = agent({
      message: {
        content: [{ text: "[skill text]", type: "text" }, image],
        customType: "skill-prompt",
        details: { args, name: "impeccable", prompt: message },
        display: true,
        role: "custom",
        timestamp: AT + 5,
      },
      messageId: "msg-5",
      type: "message_start",
    });
    expect(texts(claim(box, echo))).toEqual([]);
  });

  it("reads a skill only where the agent does: not in a shell line, a command, or glued to a word", () => {
    const read = (message: string) => {
      const { skill, text } = sentOf("a", { message }, AT).entry;
      return [skill, text];
    };
    expect(read("ship it /skill:do")).toEqual(["do", "ship it /skill:do"]);
    expect(read("ship /skill:do it")).toEqual(["do", "ship /skill:do it"]);
    expect(read("/skill:do")).toEqual(["do", "/skill:do"]);
    expect(read("!echo /skill:do")).toEqual([undefined, "!echo /skill:do"]);
    expect(read("$ echo /skill:do")).toEqual([undefined, "$ echo /skill:do"]);
    expect(read("see a/skill:do")).toEqual([undefined, "see a/skill:do"]);
  });

  it("matches a skill the agent does not know, which it shows back as the plain words typed", () => {
    const box = sends({ message: "try /skill:nope now" });
    expect(texts(claim(box, said("try /skill:nope now", AT + 5)))).toEqual([]);
  });

  it("leaves the order sent: a send's echo takes the first matching one, the rest stay behind it", () => {
    let box = sends({ message: "one" }, { message: "two" }, { message: "three" });
    box = claim(box, persisted("two", AT + 5));
    expect(texts(box)).toEqual(["one", "three"]);
  });

  it("leaves other messages alone", () => {
    const box = sends({ message: "mine" });
    expect(claim(box, said("someone else's", AT + 5)).sent).toBe(box.sent);
  });
});

describe("a message sent into a running turn", () => {
  it("draws in its queue until the agent lists it there, then the agent's list draws it", () => {
    let box = sends(
      { message: "steer me", streamingBehavior: "steer" },
      { message: "later", streamingBehavior: "followUp" },
    );
    box = claim(box, agent({ followUp: [], steering: ["steer me"], type: "queue_update" }));
    expect(texts(box)).toEqual(["later"]);
    box = claim(box, agent({ followUp: ["later"], steering: [], type: "queue_update" }));
    expect(texts(box)).toEqual([]);
  });

  it("keeps a queued send in the order sent beside an unqueued one", () => {
    let box = sends(
      { message: "first" },
      { message: "steer", streamingBehavior: "steer" },
      { message: "third" },
    );
    box = claim(box, agent({ followUp: [], steering: ["steer"], type: "queue_update" }));
    expect(texts(box)).toEqual(["first", "third"]);
    expect(box.sent.map((s) => s.queue)).toEqual([null, null]);
  });

  it("keeps its pictures while the agent lists it, which its queue's text alone does not carry", () => {
    const image = { data: "aGk=", mimeType: "image/png" };
    let box = sends(
      { images: [image], message: "", streamingBehavior: "followUp" },
      { message: "later", streamingBehavior: "followUp" },
    );
    box = claim(box, agent({ followUp: ["", "later"], steering: [], type: "queue_update" }));
    expect(box.sent).toEqual([]);
    expect(queuedImages(box.listed, "followUp", ["", "later"])).toEqual([[image], undefined]);
    // A queue holding a line no send of this page answers draws it without pictures.
    expect(queuedImages(box.listed, "steering", [""])).toEqual([undefined]);
    box = claim(box, agent({ followUp: ["later"], steering: [], type: "queue_update" }));
    expect(queuedImages(box.listed, "followUp", ["later"])).toEqual([undefined]);
    expect(box.listed.map((s) => s.body.message)).toEqual(["later"]);
  });

  it("is taken once the turn the queue fed has ended, when its queue update never named it", () => {
    let box = sends({ message: "steer me", streamingBehavior: "steer" });
    box = settle(box, "s0", null);
    box = claim(box, agent({ isTerminal: true, messages: [], type: "agent_end" }));
    expect(texts(box)).toEqual([]);
  });
});

describe("a refused send", () => {
  it("stays, marked failed with why, until it is sent again or dropped", () => {
    let box = sends({ message: "hello" });
    box = settle(box, "s0", "session not ready");
    expect(box.sent[0]).toMatchObject({ error: "session not ready", status: "failed" });
    box = claim(box, agent({ isTerminal: true, messages: [], type: "agent_end" }));
    expect(box.sent).toHaveLength(1);
    box = retry(box, "s0");
    expect(box.sent[0]).toMatchObject({ error: null, status: "sending" });
    box = settle(box, "s0", null);
    expect(box.sent[0]?.status).toBe("sent");
    expect(dismiss(box, "s0").sent).toEqual([]);
  });

  it("is not lost to a queue update that does not hold it", () => {
    let box = sends({ message: "steer", streamingBehavior: "steer" });
    box = settle(box, "s0", "refused");
    box = claim(box, agent({ followUp: [], steering: ["steer"], type: "queue_update" }));
    expect(box.sent).toHaveLength(1);
  });

  it("is answered late by nothing once it is gone", () => {
    const box = settle(sends({ message: "hello" }), "nope", "x");
    expect(box.sent[0]?.status).toBe("sending");
  });
});

describe("a conversation read again", () => {
  it("keeps what the read cannot answer: a send in flight and a refused one, not one the server took", () => {
    let box = sends({ message: "a" }, { message: "b" }, { message: "c" });
    box = settle(settle(box, "s1", "refused"), "s2", null);
    const kept: Sent[] = carry(box, []).sent.slice();
    expect(kept.map((s) => s.cid)).toEqual(["s0", "s1"]);
    expect(carry(box, []).claimed.size).toBe(0);
  });

  it("ends a send in flight whose echo the read brought, as a frame would have", () => {
    const box = sends({ message: "hello" }, { message: "again" });
    const echo = persisted("hello", AT + 5);
    expect(echo.event === "entry" && texts(carry(box, [echo.data]))).toEqual(["again"]);
  });
});
