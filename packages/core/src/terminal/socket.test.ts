import { describe, expect, it } from "vitest";
import {
  CLOSE_BEHIND,
  CLOSE_ENDED,
  CLOSE_TAKEN,
  RETRY_MAX_MS,
  resizeFrame,
  retryDelay,
  socketUrl,
  verdictOf,
} from "./socket";

describe("a terminal's socket", () => {
  it("is ws on http and wss on https, under the API's base or the page's origin", () => {
    expect(socketUrl("", "http://localhost:5173/tasks?x=1", "/api/terminals/ab/socket")).toBe(
      "ws://localhost:5173/api/terminals/ab/socket",
    );
    expect(socketUrl("", "https://overlord.example/", "/api/terminals/ab/socket")).toBe(
      "wss://overlord.example/api/terminals/ab/socket",
    );
    expect(
      socketUrl("https://api.example", "http://localhost:5173/", "/api/terminals/ab/socket"),
    ).toBe("wss://api.example/api/terminals/ab/socket");
  });

  it("reads the shell's end and another tab's take as final, any other close as attach again", () => {
    expect(verdictOf(CLOSE_ENDED)).toBe("ended");
    expect(verdictOf(CLOSE_TAKEN)).toBe("taken");
    expect(verdictOf(CLOSE_BEHIND)).toBe("retry");
    expect(verdictOf(1006)).toBe("retry");
  });

  it("backs off from half a second to its ceiling", () => {
    expect([0, 1, 2, 3].map(retryDelay)).toEqual([500, 1000, 2000, 4000]);
    expect(retryDelay(10)).toBe(RETRY_MAX_MS);
  });

  it("sends a resize as the text frame overlordd reads", () => {
    expect(JSON.parse(resizeFrame(120, 40))).toEqual({ cols: 120, rows: 40, type: "resize" });
  });
});
