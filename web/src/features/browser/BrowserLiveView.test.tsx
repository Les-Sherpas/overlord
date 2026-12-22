import type { BrowserTab } from "@overlord/api/browser/browser";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BrowserLiveSocket, BrowserLiveView } from "./BrowserLiveView";

class FakeSocket extends EventTarget {
  static readonly all: FakeSocket[] = [];
  readyState: WebSocket["readyState"] = WebSocket.CONNECTING;
  readonly sent: Record<string, unknown>[] = [];
  constructor(readonly url: string) {
    super();
    FakeSocket.all.push(this);
  }
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  open() {
    this.readyState = WebSocket.OPEN;
    this.dispatchEvent(new Event("open"));
  }
  close() {
    this.readyState = WebSocket.CLOSED;
    this.dispatchEvent(new Event("close"));
  }
}

const connect = (url: string) => new FakeSocket(url);

const last = () => {
  const socket = FakeSocket.all.at(-1);
  if (socket === undefined) {
    throw new Error("no socket was opened");
  }
  return socket;
};

const tab = (over: Partial<BrowserTab> = {}): BrowserTab => ({
  held: false,
  id: "T1",
  owner: "Ann",
  title: "Docs",
  url: "https://example.test/docs",
  ...over,
});

function say(socket: FakeSocket, message: unknown) {
  act(() => socket.dispatchEvent(new MessageEvent("message", { data: JSON.stringify(message) })));
}

/** The socket as the server leaves it: open, one state and one frame of a 1000 x 500 page. */
function openView(state = tab()) {
  render(
    <>
      <BrowserLiveSocket value={connect}>
        <BrowserLiveView id="T1" />
      </BrowserLiveSocket>
      <button type="button">After browser</button>
    </>,
  );
  const socket = last();
  act(() => socket.open());
  say(socket, { tab: state, type: "state" });
  say(socket, { data: "QUJD", height: 500, type: "frame", width: 1000 });
  return socket;
}

/** The picture is drawn 500 x 250 at (100, 40): half the page's size. */
beforeEach(() => {
  FakeSocket.all.length = 0;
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
    expect(fireEvent.keyUp(page, { code: "KeyV", key: "v" })).toBe(true);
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

  it("releases a forwarded V even when Control was pressed before V came up", () => {
    const socket = openView(tab({ held: true }));
    const page = screen.getByRole("application");
    const v = { code: "KeyV", key: "v", keyCode: 86 };
    const control = { code: "ControlLeft", key: "Control", keyCode: 17 };

    fireEvent.keyDown(page, v);
    fireEvent.keyDown(page, { ...control, ctrlKey: true });
    expect(fireEvent.keyUp(page, { ...v, ctrlKey: true })).toBe(false);
    fireEvent.keyUp(page, control);

    expect(socket.sent).toEqual([
      expect.objectContaining({ code: "KeyV", event: "keyDown", text: "v" }),
      expect.objectContaining({ code: "ControlLeft", event: "rawKeyDown" }),
      expect.objectContaining({ code: "KeyV", event: "keyUp" }),
      expect.objectContaining({ code: "ControlLeft", event: "keyUp" }),
    ]);
  });

  it("does not forward a key release when the press started on a local control", () => {
    const socket = openView(tab({ held: true }));
    const local = screen.getByRole("button", { name: "After browser" });
    const page = screen.getByRole("application");
    const space = { code: "Space", key: " ", keyCode: 32 };

    local.focus();
    fireEvent.keyDown(local, space);
    page.focus();
    expect(fireEvent.keyUp(page, space)).toBe(true);
    expect(socket.sent).toEqual([]);
  });

  it("puts the keyboard on the picture once the tab is held", async () => {
    const socket = openView();
    await userEvent.click(screen.getByRole("button", { name: "Take over" }));
    say(socket, { tab: tab({ held: true }), type: "state" });
    expect(document.activeElement).toBe(screen.getByRole("application"));
  });

  it("lets Tab and Shift+Tab leave the remote page without forwarding Tab or stranding Shift", async () => {
    const user = userEvent.setup();
    const socket = openView(tab({ held: true }));
    const handBack = screen.getByRole("button", { name: "Hand back" });
    const page = screen.getByRole("application");
    page.focus();

    await user.tab({ shift: true });
    expect(document.activeElement).toBe(handBack);
    await user.tab();
    expect(document.activeElement).toBe(page);
    await user.tab();
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Send Tab to the page" }),
    );
    await user.tab();
    await user.tab();
    await user.tab();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "After browser" }));
    expect(socket.sent).toEqual([
      expect.objectContaining({
        code: "ShiftLeft",
        event: "rawKeyDown",
        key: "Shift",
        modifiers: 8,
      }),
      expect.objectContaining({ code: "ShiftLeft", event: "keyUp", key: "Shift", modifiers: 0 }),
    ]);
  });

  it.each([
    { code: "Tab", keyCode: 9, label: "Tab", modifiers: 0 },
    { code: "Tab", keyCode: 9, label: "Shift+Tab", modifiers: 8 },
    { code: "Escape", keyCode: 27, label: "Escape", modifiers: 0 },
  ])(
    "explicitly sends $label to the remote page as a complete keystroke",
    async ({ code, keyCode, label, modifiers }) => {
      const user = userEvent.setup();
      const socket = openView();
      const name = `Send ${label} to the page`;
      expect(screen.queryByRole("button", { name })).toBeNull();

      say(socket, { tab: tab({ held: true }), type: "state" });
      screen.getByRole("button", { name }).focus();
      await user.keyboard("{Enter}");

      const key = { code, key: code, keyCode, modifiers, type: "key" };
      expect(socket.sent).toEqual([
        code === "Tab" ? { ...key, event: "keyDown", text: "\t" } : { ...key, event: "rawKeyDown" },
        { ...key, event: "keyUp" },
      ]);

      say(socket, { tab: tab(), type: "state" });
      expect(screen.queryByRole("button", { name })).toBeNull();
    },
  );

  it("lets Escape focus Hand back without sending Escape or releasing the remote tab", async () => {
    const user = userEvent.setup();
    const socket = openView(tab({ held: true }));
    const page = screen.getByRole("application");
    page.focus();

    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Hand back" }));
    expect(socket.sent).toEqual([]);
    await user.keyboard("{Enter}");
    expect(socket.sent).toEqual([{ type: "release" }]);
  });

  it.each(["gone", "closed"])("releases local input and focus when a held stream is %s", (end) => {
    const socket = openView(tab({ held: true }));
    const page = screen.getByRole("application");
    fireEvent.mouseDown(page, { button: 0, clientX: 350, clientY: 165 });
    expect(document.activeElement).toBe(page);
    socket.sent.length = 0;

    if (end === "gone") {
      say(socket, { reason: "the tab was closed", type: "gone" });
    } else {
      act(() => socket.close());
    }

    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Reconnect" }));
    expect(page.tabIndex).toBe(-1);
    expect(screen.queryByText("Held by you")).toBeNull();
    expect(fireEvent.keyDown(page, { code: "KeyA", key: "a" })).toBe(true);
    expect(fireEvent.contextMenu(page)).toBe(true);
    expect(fireEvent.wheel(page, { clientX: 350, clientY: 165, deltaY: 100 })).toBe(true);
    expect(fireEvent.paste(page, { clipboardData: { getData: () => "local" } })).toBe(true);
    fireEvent.mouseLeave(page);
    expect(socket.sent).toEqual([]);
  });

  it.each(["gone", "closed"])(
    "focuses Reconnect when the %s stream removes the focused Send keys control",
    async (end) => {
      const user = userEvent.setup();
      const socket = openView(tab({ held: true }));
      screen.getByRole("application").focus();
      await user.tab();
      const sendTab = screen.getByRole("button", { name: "Send Tab to the page" });
      expect(document.activeElement).toBe(sendTab);

      if (end === "gone") {
        say(socket, { reason: "the tab was closed", type: "gone" });
      } else {
        act(() => socket.close());
      }

      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Reconnect" }));
    },
  );

  it("leaves focus alone on disconnect after the user tabs out of the Send keys controls", async () => {
    const user = userEvent.setup();
    const socket = openView(tab({ held: true }));
    screen.getByRole("button", { name: "Send Escape to the page" }).focus();
    await user.tab();
    const outside = screen.getByRole("button", { name: "After browser" });
    expect(document.activeElement).toBe(outside);

    act(() => socket.close());

    expect(document.activeElement).toBe(outside);
  });

  it("says why a tab is gone and opens the socket again on Reconnect", async () => {
    const socket = openView(tab({ held: true }));
    say(socket, { reason: "the tab was closed", type: "gone" });
    act(() => socket.close());
    expect(screen.getByRole("status").textContent).toContain(
      "This tab is gone: the tab was closed",
    );
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Take over" }).disabled).toBe(
      true,
    );

    const before = FakeSocket.all.length;
    await userEvent.click(screen.getByRole("button", { name: "Reconnect" }));
    expect(FakeSocket.all).toHaveLength(before + 1);
    expect(socket.readyState).toBe(WebSocket.CLOSED);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("says when the socket drops", () => {
    const socket = openView();
    act(() => socket.close());
    expect(screen.getByRole("status").textContent).toContain("The stream was closed.");
  });

  it("closes a live socket to hand the tab back when the view is removed", () => {
    const socket = openView(tab({ held: true }));
    cleanup();
    expect(socket.readyState).toBe(WebSocket.CLOSED);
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
    expect(document.activeElement).toBe(screen.getByRole("application"));
  });

  it.each(["submit", "cancel"])(
    "resumes remote keyboard input after prompt %s on a held tab",
    async (action) => {
      const user = userEvent.setup();
      const dialog = { defaultPrompt: "Reader", kind: "prompt", message: "Your name?" };
      const socket = openView(tab({ dialog, held: true }));
      if (action === "submit") {
        screen.getByRole("textbox", { name: "Prompt response" }).focus();
      } else {
        screen.getByRole("button", { name: "Cancel" }).focus();
      }
      await user.keyboard("{Enter}");
      say(socket, { tab: tab({ held: true }), type: "state" });

      expect(document.activeElement).toBe(screen.getByRole("application"));
      await user.keyboard("a");
      expect(socket.sent).toEqual([
        action === "submit"
          ? { accept: true, promptText: "Reader", type: "dialog" }
          : { accept: false, type: "dialog" },
        expect.objectContaining({ event: "keyDown", key: "a" }),
        expect.objectContaining({ event: "keyUp", key: "a" }),
      ]);
    },
  );

  it.each([" café ", ""])("accepts the exact edited prompt response %j", async (response) => {
    const user = userEvent.setup();
    const dialog = { defaultPrompt: "Reader", kind: "prompt", message: "Your name?" };
    const socket = openView(tab({ dialog }));
    const input = screen.getByRole<HTMLInputElement>("textbox", { name: "Prompt response" });
    expect(input.value).toBe("Reader");
    await user.clear(input);
    if (response !== "") {
      await user.type(input, response);
    }
    say(socket, { tab: tab({ dialog, title: "New title" }), type: "state" });
    await user.keyboard("{Enter}");
    expect(socket.sent).toEqual([
      { type: "take" },
      { accept: true, promptText: response, type: "dialog" },
    ]);
  });

  it("cancels a prompt without sending text and starts the next prompt at its own default", async () => {
    const user = userEvent.setup();
    const dialog = { defaultPrompt: "First", kind: "prompt", message: "Which label?" };
    const socket = openView(tab({ dialog, held: true }));
    await user.type(screen.getByRole("textbox", { name: "Prompt response" }), " edit");
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(socket.sent).toEqual([{ accept: false, type: "dialog" }]);

    say(socket, { tab: tab({ held: true }), type: "state" });
    say(socket, {
      tab: tab({ dialog: { ...dialog, defaultPrompt: "Second" }, held: true }),
      type: "state",
    });
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Prompt response" }).value).toBe(
      "Second",
    );
  });

  it("stops the page's script on the user's word, taking the tab over first", async () => {
    const socket = openView();
    await userEvent.click(screen.getByRole("button", { name: "Stop page script" }));
    expect(socket.sent).toEqual([{ type: "take" }, { type: "stop" }]);
  });
});
