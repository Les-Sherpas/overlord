import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BrowserLiveView } from "./BrowserLiveView";

class FakeSocket {
  static readonly OPEN = 1;
  static readonly all: FakeSocket[] = [];
  readyState = 0;
  readonly sent: Record<string, unknown>[] = [];
  closed = false;
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  close() {
    this.closed = true;
  }
}

const last = () => {
  const socket = FakeSocket.all.at(-1);
  if (socket === undefined) {
    throw new Error("no socket was opened");
  }
  return socket;
};

const tab = (
  over: Partial<{ held: boolean; owner: string | null; title: string; url: string }> = {},
) => ({
  held: false,
  id: "T1",
  owner: "Ann",
  title: "Docs",
  url: "https://example.test/docs",
  ...over,
});

function say(socket: FakeSocket, message: unknown) {
  act(() => socket.onmessage?.({ data: JSON.stringify(message) }));
}

/** The socket as the server leaves it: open, one state and one frame of a 1000 x 500 page. */
function openView(state = tab()) {
  render(<BrowserLiveView id="T1" />);
  const socket = last();
  act(() => {
    socket.readyState = FakeSocket.OPEN;
    socket.onopen?.();
  });
  say(socket, { tab: state, type: "state" });
  say(socket, { data: "QUJD", height: 500, type: "frame", width: 1000 });
  return socket;
}

/** The picture is drawn 500 x 250 at (100, 40): half the page's size. */
beforeEach(() => {
  FakeSocket.all.length = 0;
  vi.stubGlobal("WebSocket", FakeSocket);
  vi.spyOn(HTMLImageElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(100, 40, 500, 250),
  );
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("the live view of a server-browser tab", () => {
  it("opens the tab's live socket and draws each frame as the page's picture", () => {
    const socket = openView();
    expect(socket.url).toMatch(/^wss?:\/\/.+\/api\/browser\/tabs\/T1\/live$/u);
    expect(screen.getByRole("img", { name: "Docs" }).getAttribute("src")).toBe(
      "data:image/jpeg;base64,QUJD",
    );
    say(socket, { data: "REVG", height: 500, type: "frame", width: 1000 });
    expect(screen.getByRole("img", { name: "Docs" }).getAttribute("src")).toBe(
      "data:image/jpeg;base64,REVG",
    );
  });

  it("names the tab, its address and the session that drives it, or says the user opened it", () => {
    const socket = openView();
    expect(screen.getByText("Docs", { selector: "span" })).toBeTruthy();
    expect(screen.getByText("https://example.test/docs")).toBeTruthy();
    expect(screen.getByText("Driven by Ann")).toBeTruthy();
    say(socket, { tab: tab({ owner: null }), type: "state" });
    expect(screen.getByText("Opened by you")).toBeTruthy();
  });

  it("takes the tab over and hands it back, each asked of the server and shown once it answers", async () => {
    const socket = openView();
    await userEvent.click(screen.getByRole("button", { name: "Take over" }));
    expect(socket.sent).toEqual([{ type: "take" }]);
    expect(screen.queryByRole("button", { name: "Hand back" })).toBeNull();

    say(socket, { tab: tab({ held: true }), type: "state" });
    expect(screen.getByText("Held by you")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Hand back" }));
    expect(socket.sent).toEqual([{ type: "take" }, { type: "release" }]);

    say(socket, { tab: tab({ held: false }), type: "state" });
    expect(screen.getByRole("button", { name: "Take over" })).toBeTruthy();
  });

  it("forwards no mouse, wheel, key or paste while the tab is not held", () => {
    const socket = openView();
    const page = screen.getByRole("application");
    fireEvent.mouseDown(page, { clientX: 350, clientY: 165 });
    fireEvent.mouseMove(page, { clientX: 350, clientY: 165 });
    const wheelAllowed = fireEvent.wheel(page, { clientX: 350, clientY: 165, deltaY: 100 });
    const keyAllowed = fireEvent.keyDown(page, { code: "KeyA", key: "a" });
    fireEvent.paste(page, { clipboardData: { getData: () => "hello" } });
    expect(socket.sent).toEqual([]);
    expect(wheelAllowed).toBe(true);
    expect(keyAllowed).toBe(true);
  });

  it("sends the pointer on the page's own pixels while held: the picture's offset scaled to the frame's size", () => {
    const socket = openView(tab({ held: true }));
    const page = screen.getByRole("application");
    // (350 - 100) / 500 * 1000 = 500, (165 - 40) / 250 * 500 = 250.
    fireEvent.mouseDown(page, { button: 0, clientX: 350, clientY: 165 });
    fireEvent.mouseUp(page, { button: 0, clientX: 350, clientY: 165 });
    fireEvent.mouseMove(page, { buttons: 0, clientX: 600, clientY: 290 });
    expect(socket.sent).toEqual([
      {
        button: "left",
        clickCount: 1,
        event: "mousePressed",
        modifiers: 0,
        type: "mouse",
        x: 500,
        y: 250,
      },
      {
        button: "left",
        clickCount: 1,
        event: "mouseReleased",
        modifiers: 0,
        type: "mouse",
        x: 500,
        y: 250,
      },
      {
        button: "none",
        clickCount: 0,
        event: "mouseMoved",
        modifiers: 0,
        type: "mouse",
        x: 1000,
        y: 500,
      },
    ]);
  });

  it("releases a button pressed on the page when the pointer leaves the picture", () => {
    const socket = openView(tab({ held: true }));
    const page = screen.getByRole("application");
    fireEvent.mouseDown(page, { button: 0, clientX: 350, clientY: 165 });
    fireEvent.mouseLeave(page);
    expect(socket.sent.map((m) => m.event)).toEqual(["mousePressed", "mouseReleased"]);
    fireEvent.mouseLeave(page);
    expect(socket.sent).toHaveLength(2);
  });

  it("scrolls the page, not the dock, with the wheel while held", () => {
    const socket = openView(tab({ held: true }));
    const allowed = fireEvent.wheel(screen.getByRole("application"), {
      clientX: 350,
      clientY: 165,
      deltaY: 120,
    });
    expect(allowed).toBe(false);
    expect(socket.sent).toEqual([
      { deltaX: 0, deltaY: 120, modifiers: 0, type: "wheel", x: 500, y: 250 },
    ]);
  });

  it("sends keys to the page while held, keeping the browser from acting on them, and pastes the clipboard as text", () => {
    const socket = openView(tab({ held: true }));
    const page = screen.getByRole("application");
    expect(fireEvent.keyDown(page, { code: "KeyA", key: "a", keyCode: 65 })).toBe(false);
    fireEvent.keyUp(page, { code: "KeyA", key: "a", keyCode: 65 });
    expect(fireEvent.keyDown(page, { code: "KeyV", ctrlKey: true, key: "v" })).toBe(true);
    fireEvent.paste(page, { clipboardData: { getData: () => "pasted" } });
    expect(socket.sent).toEqual([
      {
        code: "KeyA",
        event: "keyDown",
        key: "a",
        keyCode: 65,
        modifiers: 0,
        text: "a",
        type: "key",
      },
      { code: "KeyA", event: "keyUp", key: "a", keyCode: 65, modifiers: 0, type: "key" },
      { text: "pasted", type: "text" },
    ]);
  });

  it("puts the keyboard on the picture once the tab is held", async () => {
    const socket = openView();
    await userEvent.click(screen.getByRole("button", { name: "Take over" }));
    say(socket, { tab: tab({ held: true }), type: "state" });
    expect(document.activeElement).toBe(screen.getByRole("application"));
  });

  it("says why a tab is gone, stops taking input, and opens the socket again on Reconnect", async () => {
    const socket = openView(tab({ held: true }));
    say(socket, { reason: "the tab was closed", type: "gone" });
    act(() => socket.onclose?.());
    expect(screen.getByRole("status").textContent).toContain(
      "This tab is gone: the tab was closed",
    );
    expect((screen.getByRole("button", { name: "Hand back" }) as HTMLButtonElement).disabled).toBe(
      true,
    );

    const before = FakeSocket.all.length;
    await userEvent.click(screen.getByRole("button", { name: "Reconnect" }));
    expect(FakeSocket.all).toHaveLength(before + 1);
    expect(socket.closed).toBe(true);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("says a dropped socket was closed, and hands the tab back by closing its socket when the tab leaves", () => {
    const socket = openView();
    act(() => socket.onclose?.());
    expect(screen.getByRole("status").textContent).toContain("The stream was closed.");
    cleanup();
    expect(socket.closed).toBe(true);
  });
  it("shows the dialog the page waits on and answers it, taking the tab over first when it is not held", async () => {
    const socket = openView();
    expect(screen.queryByRole("alert")).toBeNull();
    say(socket, {
      tab: {
        ...tab(),
        dialog: { defaultPrompt: "", kind: "confirm", message: "Leave this page?" },
      },
      type: "state",
    });
    expect(screen.getByRole("alert").textContent).toContain("Leave this page?");
    await userEvent.click(screen.getByRole("button", { name: "OK" }));
    expect(socket.sent).toEqual([{ type: "take" }, { accept: true, type: "dialog" }]);

    say(socket, { tab: tab({ held: true }), type: "state" });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("stops the page's script on the user's word, taking the tab over first", async () => {
    const socket = openView();
    await userEvent.click(screen.getByRole("button", { name: "Stop page script" }));
    expect(socket.sent).toEqual([{ type: "take" }, { type: "stop" }]);
  });
});
