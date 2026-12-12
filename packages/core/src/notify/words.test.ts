import { describe, expect, it } from "vitest";
import { BODY_CHARS, firstSentence, reasonParts, titleAndBody } from "./words";

describe("reasonParts", () => {
  it("keeps a short plain sentence as the body", () => {
    expect(reasonParts("The network dropped the request.")).toEqual({
      body: "The network dropped the request.",
    });
  });

  it("puts a status, a multi-line text, a stack or braces behind Details", () => {
    for (const raw of [
      "overlordd refused the request: 409 Conflict",
      "slot #452 is called\nrevoke the call first",
      "TypeError at index.js:12",
      '{"error":"nope"}',
    ]) {
      expect(reasonParts(raw)).toEqual({ details: raw });
    }
  });

  it("puts a sentence too long for two lines behind Details", () => {
    const long = "word ".repeat(BODY_CHARS / 4);
    expect(reasonParts(long)).toEqual({ details: long.trim() });
  });

  it("says nothing for an empty reason", () => {
    expect(reasonParts("  ")).toEqual({});
  });
});

describe("titleAndBody", () => {
  it("splits a done label at its colon: the action, then what it acted on", () => {
    expect(titleAndBody("Marked done: Ask Clément whether the claim went through")).toEqual({
      body: "Ask Clément whether the claim went through",
      title: "Marked done",
    });
  });

  it("splits a bulk label at its first clause", () => {
    expect(titleAndBody("3 of 5 put back; 2 refused (a, b): not allowed")).toEqual({
      body: "2 refused (a, b): not allowed",
      title: "3 of 5 put back",
    });
  });

  it("leaves a label with no early separator whole", () => {
    expect(titleAndBody("A very long label without any separator close to its start: x")).toEqual({
      title: "A very long label without any separator close to its start: x",
    });
    expect(titleAndBody("overlord restarted")).toEqual({ title: "overlord restarted" });
  });
});

describe("firstSentence", () => {
  it("splits two short sentences into a title and a body", () => {
    expect(firstSentence("Mimic is not ready. Its proxy needs attention in Settings.")).toEqual({
      body: "Its proxy needs attention in Settings.",
      title: "Mimic is not ready.",
    });
  });

  it("leaves one sentence whole", () => {
    expect(firstSentence("The clipboard is blocked for this page.")).toEqual({
      title: "The clipboard is blocked for this page.",
    });
  });
});
