import type { BrowserTab } from "@overlord/api/browser/browser";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { expect, fn, screen, userEvent } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { useDock } from "@/features/dock/DockProvider";
import { withDock, withDockFrame, withDockTab } from "../../../.storybook/dock";
import { BrowserLiveSocket, BrowserLiveView } from "./BrowserLiveView";

const PAGE = { height: 540, width: 960 };
const previewWebSocket = globalThis.WebSocket;

/** A page's picture, drawn on a canvas so the story ships no image. */
function picture(): string {
  const canvas = document.createElement("canvas");
  canvas.width = PAGE.width;
  canvas.height = PAGE.height;
  const ctx = canvas.getContext("2d");
  if (ctx !== null) {
    const color = (token: string) =>
      getComputedStyle(document.documentElement).getPropertyValue(token).trim() || "gray";
    ctx.fillStyle = color("--muted");
    ctx.fillRect(0, 0, PAGE.width, PAGE.height);
    ctx.fillStyle = color("--foreground");
    ctx.font = "32px sans-serif";
    ctx.fillText("Overlord docs", 48, 90);
    ctx.fillStyle = color("--border");
    for (let y = 130; y < 480; y += 44) {
      ctx.fillRect(48, y, PAGE.width - 96, 20);
    }
  }
  return canvas.toDataURL("image/jpeg").split(",")[1] ?? "";
}

type Script = {
  readonly held: boolean;
  readonly gone: string | null;
  readonly dialog?: BrowserTab["dialog"];
  readonly onKey?: (message: unknown) => void;
};

const TAB: BrowserTab = {
  held: false,
  id: "T1",
  owner: "Quill-7c1e",
  title: "Overlord docs",
  url: "https://example.test/docs/overview",
};

/** A socket that plays the server: its state and a frame, `take` and `release` answered, a `gone` when the script says. */
class ScriptedSocket extends EventTarget {
  readyState: WebSocket["readyState"] = WebSocket.CONNECTING;
  private held: boolean;
  private dialog: Script["dialog"];
  private readonly startup: number;
  constructor(private readonly script: Script) {
    super();
    this.held = script.held;
    this.dialog = script.dialog;
    this.startup = window.setTimeout(() => {
      this.readyState = WebSocket.OPEN;
      this.dispatchEvent(new Event("open"));
      if (script.gone !== null) {
        this.tell({ reason: script.gone, type: "gone" });
        this.close();
        return;
      }
      this.state();
      this.tell({ data: picture(), type: "frame", ...PAGE });
    });
  }
  private tell(message: unknown) {
    this.dispatchEvent(new MessageEvent("message", { data: JSON.stringify(message) }));
  }
  private state() {
    this.tell({ tab: { ...TAB, dialog: this.dialog, held: this.held }, type: "state" });
  }
  send(text: string) {
    const message = JSON.parse(text) as { type: string };
    if (message.type === "take" || message.type === "release") {
      this.held = message.type === "take";
      this.state();
    } else if (message.type === "dialog") {
      this.dialog = null;
      this.state();
    } else if (message.type === "key") {
      this.script.onKey?.(message);
    }
  }
  close() {
    clearTimeout(this.startup);
    this.readyState = WebSocket.CLOSED;
    this.dispatchEvent(new Event("close"));
  }
}

function ScriptedBrowser({
  children,
  script,
}: {
  readonly children: ReactNode;
  readonly script: Script;
}) {
  const connect = useMemo(() => () => new ScriptedSocket(script), [script]);
  return <BrowserLiveSocket value={connect}>{children}</BrowserLiveSocket>;
}

/** A page with the dock beside it, the tab opened in it as the Browser page opens it. */
function OpenedFromThePage() {
  const open = useDock().browsers.open;
  useEffect(() => open(TAB.id, TAB.title), [open]);
  return <p className="text-sm text-muted-foreground">The Browser page.</p>;
}

const meta = {
  args: { id: TAB.id },
  component: BrowserLiveView,
  decorators: [
    (Story, { parameters }) => (
      <ScriptedBrowser script={parameters.script as Script}>
        <Story />
      </ScriptedBrowser>
    ),
    withDockTab,
    withDock,
  ],
  parameters: { layout: "fullscreen", script: { gone: null, held: false } satisfies Script },
  title: "Organisms/Browser/BrowserLiveView",
} satisfies Meta<typeof BrowserLiveView>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Streaming, not held: the owner, the title and address, and Take over. */
export const Streaming: Story = {
  play: async () => {
    await expect(await screen.findByRole("img", { name: "Overlord docs" })).toBeVisible();
    await expect(screen.getByText("Driven by Quill-7c1e")).toBeVisible();
    await expect(globalThis.WebSocket).toBe(previewWebSocket);
  },
};

export const StreamingDark: Story = { ...Streaming, globals: { theme: "dark" } };

function RemountExample({ id }: { readonly id: string }) {
  const [shown, setShown] = useState(true);
  return (
    <>
      <Button onClick={() => setShown(!shown)} variant="outline">
        {shown ? "Unmount live view" : "Mount live view"}
      </Button>
      {shown ? <BrowserLiveView id={id} /> : null}
    </>
  );
}

/** Closing the viewer and reopening it still uses a fresh scripted socket without touching the browser's constructor. */
export const Remount: Story = {
  play: async () => {
    await expect(await screen.findByRole("img", { name: "Overlord docs" })).toBeVisible();
    await expect(globalThis.WebSocket).toBe(previewWebSocket);
    await userEvent.click(screen.getByRole("button", { name: "Unmount live view" }));
    await expect(screen.queryByRole("img", { name: "Overlord docs" })).not.toBeInTheDocument();
    await expect(globalThis.WebSocket).toBe(previewWebSocket);
    await userEvent.click(screen.getByRole("button", { name: "Mount live view" }));
    await expect(await screen.findByRole("img", { name: "Overlord docs" })).toBeVisible();
    await expect(globalThis.WebSocket).toBe(previewWebSocket);
  },
  render: ({ id }) => <RemountExample id={id} />,
};

/** Take over holds the tab, and Hand back lets its session go on. */
export const TakeOverAndHandBack: Story = {
  play: async () => {
    await userEvent.click(await screen.findByRole("button", { name: "Take over" }));
    const handBack = await screen.findByRole("button", { name: "Hand back" });
    await expect(screen.getByRole("application")).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect(handBack).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect(await screen.findByRole("button", { name: "Take over" })).toBeVisible();
  },
};

/** Already held when the tab opens. */
export const Held: Story = { parameters: { script: { gone: null, held: true } } };

const onKey = fn<(message: unknown) => void>();

/** Local focus keys leave the picture; the named controls forward them to the scripted page instead. */
export const KeyboardControls: Story = {
  parameters: { script: { gone: null, held: true, onKey } satisfies Script },
  play: async () => {
    const handBack = await screen.findByRole("button", { name: "Hand back" });
    const page = screen.getByRole("application");
    onKey.mockClear();
    page.focus();
    await userEvent.tab({ shift: true });
    await expect(handBack).toHaveFocus();
    await userEvent.tab();
    await expect(page).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect(handBack).toHaveFocus();
    await expect(onKey).not.toHaveBeenCalledWith(expect.objectContaining({ key: "Tab" }));
    await expect(onKey).not.toHaveBeenCalledWith(expect.objectContaining({ key: "Escape" }));
    onKey.mockClear();

    await userEvent.tab();
    for (const label of ["Tab", "Shift+Tab", "Escape"]) {
      await userEvent.tab();
      await expect(screen.getByRole("button", { name: `Send ${label} to the page` })).toHaveFocus();
      await userEvent.keyboard("{Enter}");
    }
    await expect(onKey.mock.calls.map(([message]) => message)).toEqual([
      expect.objectContaining({ event: "keyDown", key: "Tab", modifiers: 0 }),
      expect.objectContaining({ event: "keyUp", key: "Tab", modifiers: 0 }),
      expect.objectContaining({ event: "keyDown", key: "Tab", modifiers: 8 }),
      expect.objectContaining({ event: "keyUp", key: "Tab", modifiers: 8 }),
      expect.objectContaining({ event: "rawKeyDown", key: "Escape", modifiers: 0 }),
      expect.objectContaining({ event: "keyUp", key: "Escape", modifiers: 0 }),
    ]);
    await userEvent.tab();
    await expect(screen.getByRole("button", { name: "After browser" })).toHaveFocus();
  },
  render: ({ id }) => (
    <>
      <BrowserLiveView id={id} />
      <Button variant="outline">After browser</Button>
    </>
  ),
};

/** A prompt from the remote page can be answered in the dock. */
export const Prompt: Story = {
  parameters: {
    script: {
      dialog: { defaultPrompt: "Reader", kind: "prompt", message: "What name should we display?" },
    },
  },
};

/** A held tab can resume keyboard input as soon as the prompt is answered or cancelled. */
export const HeldPrompt: Story = {
  parameters: {
    script: {
      dialog: { defaultPrompt: "Reader", kind: "prompt", message: "What name should we display?" },
      gone: null,
      held: true,
    } satisfies Script,
  },
};

/** The tab closed: the server's reason, and Reconnect. */
export const Gone: Story = {
  parameters: { script: { gone: "the tab was closed", held: false } },
  play: async () => {
    await expect(await screen.findByText("This tab is gone: the tab was closed")).toBeVisible();
  },
};

/** The whole window: the Browser page opens the tab in the dock beside it. */
export const OpenedInTheDock: Story = {
  decorators: [withDockFrame],
  parameters: { host: "page" },
  render: () => <OpenedFromThePage />,
};
