import type { BrowserTab } from "@overlord/api/browser/browser";
import { describe, expect, it } from "vitest";
import {
  buttonOf,
  dialogFrame,
  frameOf,
  groupByOwner,
  heldButtonOf,
  isPasteShortcut,
  type KeyInput,
  keyFrame,
  modifiersOf,
  mouseFrame,
  pagePoint,
  parseLive,
  STOP,
  textFrame,
  wheelFrame,
  wheelPixels,
} from "./live";

const KEY: KeyInput = {
  altKey: false,
  code: "KeyA",
  ctrlKey: false,
  key: "a",
  keyCode: 65,
  metaKey: false,
  shiftKey: false,
};

describe("what the live socket sends", () => {
  it("reads a frame, a state and a gone, and nothing else", () => {
    expect(parseLive('{"type":"frame","data":"AAA","width":800,"height":600}')).toEqual({
      data: "AAA",
      height: 600,
      type: "frame",
      width: 800,
    });
    expect(parseLive('{"type":"gone","reason":"closed"}')).toEqual({
      reason: "closed",
      type: "gone",
    });
    const tab = { held: false, id: "T", owner: null, title: "t", url: "u" };
    expect(parseLive(JSON.stringify({ tab, type: "state" }))).toEqual({ tab, type: "state" });
    expect(parseLive('{"type":"frame","data":"AAA","width":0,"height":600}')).toBeNull();
    expect(parseLive('{"type":"other"}')).toBeNull();
    expect(parseLive("not json")).toBeNull();
  });

  it("draws a frame as a JPEG data URL at the page's size", () => {
    expect(frameOf({ data: "QUJD", height: 10, type: "frame", width: 20 })).toEqual({
      height: 10,
      src: "data:image/jpeg;base64,QUJD",
      width: 20,
    });
  });
});

describe("where a pointer lands on the page", () => {
  const page = { height: 1000, width: 2000 };

  it("scales the offset in the shown picture to the page's CSS pixels", () => {
    const shown = { height: 250, left: 100, top: 40, width: 500 };
    expect(pagePoint(shown, page, { x: 350, y: 165 })).toEqual({ x: 1000, y: 500 });
  });

  it("holds a pointer past the picture's edge on the page", () => {
    const shown = { height: 250, left: 100, top: 40, width: 500 };
    expect(pagePoint(shown, page, { x: 90, y: 1000 })).toEqual({ x: 0, y: 1000 });
  });

  it("answers the origin for a picture that is not laid out", () => {
    expect(pagePoint({ height: 0, left: 0, top: 0, width: 0 }, page, { x: 5, y: 5 })).toEqual({
      x: 0,
      y: 0,
    });
  });
});

describe("what the page is sent", () => {
  it("names the mouse button of a press and of a move", () => {
    expect([0, 1, 2, 9].map(buttonOf)).toEqual(["left", "middle", "right", "left"]);
    expect([0, 1, 2, 4].map(heldButtonOf)).toEqual(["none", "left", "right", "middle"]);
  });

  it("sends exactly the shapes the socket takes", () => {
    expect(
      JSON.parse(
        mouseFrame({
          event: "mousePressed",
          at: { x: 3, y: 4 },
          button: "left",
          clickCount: 2,
          modifiers: 8,
        }),
      ),
    ).toEqual({
      button: "left",
      clickCount: 2,
      event: "mousePressed",
      modifiers: 8,
      type: "mouse",
      x: 3,
      y: 4,
    });
    expect(JSON.parse(wheelFrame({ x: 1, y: 2 }, 0, 120, 2))).toEqual({
      deltaX: 0,
      deltaY: 120,
      modifiers: 2,
      type: "wheel",
      x: 1,
      y: 2,
    });
    expect(JSON.parse(textFrame("héllo"))).toEqual({ text: "héllo", type: "text" });
  });

  it("combines the modifiers as CDP's bitmask", () => {
    expect(modifiersOf({ altKey: true, ctrlKey: true, metaKey: true, shiftKey: true })).toBe(15);
    expect(modifiersOf({ altKey: false, ctrlKey: true, metaKey: false, shiftKey: true })).toBe(10);
  });

  it("turns a wheel's lines and pages into pixels", () => {
    expect(wheelPixels(3, 0, 800)).toBe(3);
    expect(wheelPixels(3, 1, 800)).toBe(48);
    expect(wheelPixels(1, 2, 800)).toBe(800);
  });

  it("sends a typing key down with its text, a shortcut or a key with no character raw, and a release bare", () => {
    expect(JSON.parse(keyFrame("down", KEY))).toMatchObject({
      event: "keyDown",
      key: "a",
      text: "a",
    });
    expect(JSON.parse(keyFrame("down", { ...KEY, key: "Enter", code: "Enter" }))).toMatchObject({
      event: "keyDown",
      text: "\r",
    });
    const arrow = JSON.parse(keyFrame("down", { ...KEY, key: "ArrowLeft", code: "ArrowLeft" }));
    expect(arrow.event).toBe("rawKeyDown");
    expect(arrow).not.toHaveProperty("text");
    const shortcut = JSON.parse(keyFrame("down", { ...KEY, ctrlKey: true }));
    expect(shortcut).toMatchObject({ event: "rawKeyDown", modifiers: 2 });
    expect(shortcut).not.toHaveProperty("text");
    const up = JSON.parse(keyFrame("up", KEY));
    expect(up.event).toBe("keyUp");
    expect(up).not.toHaveProperty("text");
  });

  it("leaves the paste shortcut to the browser's paste event", () => {
    expect(isPasteShortcut({ ...KEY, key: "v", ctrlKey: true })).toBe(true);
    expect(isPasteShortcut({ ...KEY, key: "V", metaKey: true })).toBe(true);
    expect(isPasteShortcut({ ...KEY, key: "v" })).toBe(false);
  });
});

describe("the user's answers to the page", () => {
  it("answers a dialog, with the prompt's text only when there is one", () => {
    expect(JSON.parse(dialogFrame(true))).toEqual({ accept: true, type: "dialog" });
    expect(JSON.parse(dialogFrame(true, "ok"))).toEqual({
      accept: true,
      promptText: "ok",
      type: "dialog",
    });
    expect(JSON.parse(STOP)).toEqual({ type: "stop" });
  });

  it("reads a tab's open dialog off the socket", () => {
    const tab = {
      dialog: { defaultPrompt: "", kind: "alert", message: "hi" },
      held: false,
      id: "T",
      owner: null,
      title: "t",
      url: "u",
    };
    expect(parseLive(JSON.stringify({ tab, type: "state" }))).toEqual({ tab, type: "state" });
  });
});

describe("the tabs by owning session", () => {
  const tab = (id: string, owner: string | null): BrowserTab => ({
    held: false,
    id,
    owner,
    title: id,
    url: `https://x/${id}`,
  });

  it("groups by session in name order with the user's own tabs last, each group in the tabs' order", () => {
    const groups = groupByOwner([
      tab("1", null),
      tab("2", "Zed"),
      tab("3", "Ann"),
      tab("4", "Zed"),
      tab("5", null),
    ]);
    expect(groups.map((g) => [g.session, g.tabs.map((t) => t.id)])).toEqual([
      ["Ann", ["3"]],
      ["Zed", ["2", "4"]],
      [null, ["1", "5"]],
    ]);
  });

  it("reads a tab with no owner field as the user's", () => {
    const { owner: _o, ...bare } = tab("1", null);
    expect(groupByOwner([bare]).map((g) => g.session)).toEqual([null]);
  });

  it("is empty for no tabs", () => {
    expect(groupByOwner([])).toEqual([]);
  });
});
