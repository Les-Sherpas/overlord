import { describe, expect, it, vi } from "vitest";
import { frameToken, postToFrame, readFrameMessage } from "./lavishProtocol";

const SRC =
  "/lavish/v/c4p/artifact/k3y/index.html?artifact_load_token=tok-2&artifact_revision=2&overlord_scheme=dark";

/** A frame's window, and a message from `source` carrying `data`. */
function frame() {
  return { postMessage: vi.fn() };
}

function message(data: unknown, source: unknown) {
  return { data, source };
}

describe("readFrameMessage", () => {
  it("reads the SDK's messages from the frame's window with the frame's load token", () => {
    const win = frame();
    expect(
      readFrameMessage(
        message(
          { artifact_load_token: "tok-2", title: "Billing", type: "lavish:documentMeta" },
          win,
        ),
        win,
        "tok-2",
      ),
    ).toEqual({ artifact_load_token: "tok-2", title: "Billing", type: "lavish:documentMeta" });
    expect(
      readFrameMessage(
        message({ artifact_load_token: "tok-2", type: "lavish:scroll", x: 0, y: 340 }, win),
        win,
        "tok-2",
      ),
    ).toMatchObject({ type: "lavish:scroll", y: 340 });
    expect(
      readFrameMessage(
        message(
          { artifact_load_token: "tok-2", enabled: true, type: "lavish:annotationMode" },
          win,
        ),
        win,
        "tok-2",
      ),
    ).toMatchObject({ enabled: true });
  });

  it("drops a message from another window, an older load, a malformed one and an unknown type", () => {
    const win = frame();
    const meta = { artifact_load_token: "tok-2", title: "x", type: "lavish:documentMeta" };
    expect(readFrameMessage(message(meta, frame()), win, "tok-2")).toBeNull();
    expect(readFrameMessage(message(meta, win), win, "tok-1")).toBeNull();
    expect(readFrameMessage(message(meta, win), null, "tok-2")).toBeNull();
    expect(
      readFrameMessage(message({ ...meta, artifact_load_token: undefined }, win), win, "tok-2"),
    ).toBeNull();
    expect(
      readFrameMessage(
        message({ artifact_load_token: "tok-2", type: "lavish:scroll", x: "0" }, win),
        win,
        "tok-2",
      ),
    ).toBeNull();
    expect(
      readFrameMessage(
        message({ artifact_load_token: "tok-2", type: "lavish:endSession" }, win),
        win,
        "tok-2",
      ),
    ).toBeNull();
    expect(readFrameMessage(message("lavish:documentMeta", win), win, "tok-2")).toBeNull();
  });
});

describe("postToFrame and frameToken", () => {
  it("posts to the frame's opaque origin with target *, and reads a src's load token", () => {
    const win = frame();
    const post = win.postMessage;
    postToFrame(win, { enabled: false, type: "lavish:setAnnotationMode" });
    expect(post).toHaveBeenCalledWith({ enabled: false, type: "lavish:setAnnotationMode" }, "*");
    postToFrame(win, { selector: "#plans", type: "lavish:revealElement" });
    expect(post).toHaveBeenCalledWith({ selector: "#plans", type: "lavish:revealElement" }, "*");
    postToFrame(win, { on: true, type: "overlord:citeElement" });
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:citeElement" }, "*");
    expect(frameToken(SRC)).toBe("tok-2");
    expect(frameToken("/lavish/v/c4p/artifact/k3y/index.html")).toBe("");
  });
});
