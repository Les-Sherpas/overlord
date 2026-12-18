import { describe, expect, it } from "vitest";
import { THEME_TOKENS } from "../theme/themeTokens";
import {
  badgeOf,
  failureDetails,
  frameToken,
  initFrame,
  readFrameMessage,
  resultFrame,
  SUBTITLE_MAX,
  subtitleOf,
  themeTokensOf,
} from "./bridge";

const FRAME = { postMessage: () => undefined };
const TOKEN = "tok-1";
const READY = { kind: "ready", token: TOKEN, v: 1 };
const BADGE = {
  action: { a: "setBadge", count: 2, label: "notes" },
  id: 7,
  kind: "action",
  token: TOKEN,
  v: 1,
};

describe("which message of a frame counts", () => {
  it("accepts a ready and an action from the frame's window with its token", () => {
    expect(readFrameMessage({ data: READY, source: FRAME }, FRAME, TOKEN)).toEqual({
      kind: "message",
      message: READY,
    });
    expect(readFrameMessage({ data: BADGE, source: FRAME }, FRAME, TOKEN)).toEqual({
      kind: "message",
      message: BADGE,
    });
  });

  it("ignores a message from any other window, and from no frame at all", () => {
    expect(readFrameMessage({ data: READY, source: {} }, FRAME, TOKEN)).toEqual({
      kind: "ignored",
    });
    expect(readFrameMessage({ data: READY, source: null }, null, TOKEN)).toEqual({
      kind: "ignored",
    });
  });

  it("ignores a message with another frame's token, or none, or that is not an object", () => {
    expect(
      readFrameMessage({ data: { ...READY, token: "tok-2" }, source: FRAME }, FRAME, TOKEN),
    ).toEqual({
      kind: "ignored",
    });
    expect(
      readFrameMessage({ data: { kind: "ready", v: 1 }, source: FRAME }, FRAME, TOKEN),
    ).toEqual({
      kind: "ignored",
    });
    expect(readFrameMessage({ data: "ready", source: FRAME }, FRAME, TOKEN)).toEqual({
      kind: "ignored",
    });
    expect(readFrameMessage({ data: null, source: FRAME }, FRAME, TOKEN)).toEqual({
      kind: "ignored",
    });
  });

  it("calls a message of the frame with its token that breaks the schema malformed", () => {
    for (const data of [
      { ...READY, v: 2 },
      { ...BADGE, action: { a: "openUrl", url: 3 } },
      { ...BADGE, action: { a: "openFile", path: "/x" } },
      { id: 1, kind: "call", op: "sessions.kill", params: {}, token: TOKEN, v: 1 },
      { ...BADGE, action: { a: "setBadge", count: "2", label: "n" } },
      { kind: "nope", token: TOKEN, v: 1 },
    ]) {
      expect(readFrameMessage({ data, source: FRAME }, FRAME, TOKEN).kind).toBe("malformed");
    }
  });

  it("names the field of a malformed message, inside the branch of its kind", () => {
    const problem = (data: unknown): string => {
      const read = readFrameMessage({ data, source: FRAME }, FRAME, TOKEN);
      return read.kind === "malformed" ? read.problem : `not malformed: ${read.kind}`;
    };
    const pins = { id: 3, kind: "subscribe", token: TOKEN, topics: ["pins"], v: 1 };
    expect(problem(pins)).toMatch(/^topics\[0\]: "pins" \(.*"snapshot".*"plugin-files"/u);
    expect(problem({ ...BADGE, action: { a: "setBadge", count: "2", label: "n" } })).toMatch(
      /^action\.count: "2" \(/u,
    );
    expect(problem({ kind: "nope", token: TOKEN, v: 1 })).toMatch(
      /^kind: "nope" \(expected one of "ready"\|"key"\|.*"subscribe"/u,
    );
    expect(problem({ ...BADGE, action: { a: "explode" } })).toMatch(
      /^action\.a: "explode" \(expected one of "setBadge"\|/u,
    );
  });

  it("accepts a call of a known operation and an openUrl action", () => {
    const call = { id: 2, kind: "call", op: "sessions.list", params: {}, token: TOKEN, v: 1 };
    const open = { ...BADGE, action: { a: "openUrl", url: "https://x.test" } };
    for (const data of [call, open]) {
      expect(readFrameMessage({ data, source: FRAME }, FRAME, TOKEN)).toEqual({
        kind: "message",
        message: data,
      });
    }
  });

  it("reads the load token out of a frame's src", () => {
    expect(frameToken("/plugins/v/c/index.html?plugin_load_token=abc")).toBe("abc");
    expect(frameToken("/plugins/v/c/index.html")).toBe("");
  });
});

describe("the frames the host posts", () => {
  it("builds init with the kinds granted and those permissions in full, and a result by its outcome", () => {
    const theme = themeTokensOf("dark", () => " #fff ", { mono: "m", sans: "s" }, 1);
    const host = { contract: { major: 1, minor: 0 }, overlord_version: "10.1.0" };
    const plugin = { id: "p@m", screen: "main", version: "1.0.0", workspace: { name: "overlord" } };
    const granted = initFrame({
      grants: [{ kind: "sessions.read" }, { kind: "links", origins: ["https://github.com"] }],
      host,
      plugin,
      surface: "tab",
      theme,
    });
    expect(granted).toMatchObject({
      grants: ["sessions.read", "links"],
      permissions: [{ kind: "sessions.read" }, { kind: "links", origins: ["https://github.com"] }],
    });
    const init = initFrame({
      grants: [],
      host,
      plugin,
      surface: "card",
      theme,
    });
    expect(init).toMatchObject({
      grants: [],
      kind: "init",
      permissions: [],
      surface: "card",
      v: 1,
    });
    expect(resultFrame(3, { ok: true, value: null })).toEqual({
      id: 3,
      kind: "result",
      ok: true,
      v: 1,
      value: null,
    });
    expect(resultFrame(4, { error: { code: "unsupported", message: "no" }, ok: false })).toEqual({
      error: { code: "unsupported", message: "no" },
      id: 4,
      kind: "result",
      ok: false,
      v: 1,
    });
  });

  it("gives every colour token the page resolves, trimmed, by its name", () => {
    const seen: string[] = [];
    const theme = themeTokensOf(
      "light",
      (property) => {
        seen.push(property);
        return ` v:${property} `;
      },
      { mono: "m", sans: "s" },
      1.25,
    );
    expect(Object.keys(theme.colours)).toEqual([...THEME_TOKENS]);
    expect(theme.text_scale).toBe(1.25);
    expect(theme.colours["primary"]).toBe("v:--primary");
    expect(seen).toHaveLength(THEME_TOKENS.length);
    expect(theme.scheme).toBe("light");
    expect(theme.fonts).toEqual({ mono: "m", sans: "s" });
  });
});

describe("what a frame asks of its tab", () => {
  it("shows a badge for a positive count and none for no count or none counted", () => {
    expect(badgeOf(3, "notes")).toEqual({ count: 3, label: "notes" });
    expect(badgeOf(0, "notes")).toBeNull();
    expect(badgeOf(null, "notes")).toBeNull();
  });

  it("trims a sub-title, cuts it, and drops an empty one", () => {
    expect(subtitleOf("  Today ")).toBe("Today");
    expect(subtitleOf("x".repeat(SUBTITLE_MAX + 10))).toHaveLength(SUBTITLE_MAX);
    expect(subtitleOf("   ")).toBeNull();
    expect(subtitleOf(null)).toBeNull();
  });

  it("says each way a screen can fail", () => {
    expect(failureDetails({ kind: "mint", message: "409" })).toContain("409");
    expect(failureDetails({ kind: "not-ready" })).toContain("8 seconds");
    expect(failureDetails({ kind: "malformed", problem: 'topics[0]: "pins"' })).toBe(
      'The screen sent a message that is not part of contract 1: topics[0]: "pins".',
    );
  });
});
