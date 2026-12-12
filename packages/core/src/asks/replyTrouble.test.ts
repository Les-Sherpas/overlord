import type { AskAnswerFailure } from "@overlord/api/asks/answer";
import { describe, expect, it } from "vitest";
import { replyTrouble } from "./replyTrouble";

const KEPT = "Not sent; your answers are still here.";
const NO_WORD = "No word back; your answers are still here.";

const refused = (status: number, error?: string): AskAnswerFailure => ({
  error: error === undefined ? null : { error },
  status,
});

describe("replyTrouble", () => {
  it.each([
    ["answered", "Cid's ask was already answered, so this reply was not sent."],
    ["cancelled", "Cid's ask was already declined, so this reply was not sent."],
    ["gone", "Cid is no longer waiting on this ask, so this reply was not sent."],
    ["pending", "Cid's ask could not take a reply just now, so this one was not sent."],
  ])("reads an ask already %s as a reply not sent", (state, text) => {
    expect(replyTrouble(refused(409, `ask 1 is ${state}`), "Cid")).toEqual({
      sent: "no",
      text,
      title: KEPT,
    });
  });

  it("reads a missing ask as a reply not sent", () => {
    expect(replyTrouble(refused(404, "no such ask"), "Cid")).toEqual({
      sent: "no",
      text: "Cid's ask no longer exists, so this reply was not sent.",
      title: KEPT,
    });
  });

  it("reads a refused request as not sent, with the server's words when it gave any", () => {
    expect(replyTrouble(refused(400, "body too large"), "Cid")).toEqual({
      sent: "no",
      text: "The server refused the reply: body too large",
      title: KEPT,
    });
    expect(replyTrouble(refused(400), "Cid").text).toBe("The server refused the reply.");
  });

  it.each([401, 403])("reads a %i as a sign-in to renew, the reply not sent", (status) => {
    const trouble = replyTrouble(refused(status, "sign in first"), "Cid");
    expect(trouble).toMatchObject({ sent: "no", title: KEPT });
    expect(trouble.text).toMatch(/^Your sign-in has expired or was refused/u);
  });

  it.each([409, 503])("reads a %i past the settle as taken but not delivered", (status) => {
    expect(replyTrouble(refused(status, "rpc Cid is not running"), "Cid")).toEqual({
      sent: "undelivered",
      text: "The server took the reply but could not pass it on to Cid (rpc Cid is not running), so Cid's ask closed without an answer.",
      title: "Not delivered.",
    });
    expect(replyTrouble(refused(status), "Cid").text).toBe(
      "The server took the reply but could not pass it on to Cid, so Cid's ask closed without an answer.",
    );
  });

  it("never says a reply was not sent when the server failed or no answer came back", () => {
    expect(replyTrouble(refused(500, "boom"), "Cid")).toEqual({
      sent: "unknown",
      text: "The server failed while handling the reply, so it is unclear whether Cid got the reply. If the ask is still waiting, send again.",
      title: NO_WORD,
    });
    expect(
      replyTrouble({ error: new TypeError("Failed to fetch"), status: null }, "Cid").text,
    ).toMatch(/^The server could not be reached, /u);
    expect(replyTrouble({ error: new SyntaxError("bad json"), status: null }, "Cid")).toMatchObject(
      {
        sent: "unknown",
        text: expect.stringMatching(/^The server's response could not be read, /u),
      },
    );
  });
});
