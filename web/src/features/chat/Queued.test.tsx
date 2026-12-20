import type { Queue } from "@overlord/core/chat/fold";
import { type Sent, sentOf } from "@overlord/core/chat/outbox";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { lastNotice } from "@/test/notices";
import { Queued } from "./Queued";

const HTTPS = "Use the https remote instead.";
const REBASE = "And then rebase #588.";

function draw(
  over: {
    readonly deliver?: (message: string, kind: keyof Queue) => Promise<unknown>;
    readonly listed?: readonly Sent[];
    readonly queue?: Queue;
    readonly remove?: (message: string, kind: keyof Queue) => Promise<unknown>;
  } = {},
) {
  const deliver = vi.fn(over.deliver ?? (() => Promise.resolve()));
  const remove = vi.fn(over.remove ?? (() => Promise.resolve()));
  render(
    <Queued
      deliver={deliver}
      dismiss={() => undefined}
      listed={over.listed ?? []}
      queue={over.queue ?? { followUp: [], steering: [HTTPS] }}
      remove={remove}
      resend={() => undefined}
      unsent={[]}
    />,
  );
  return { deliver, remove };
}

const button = (name: string | RegExp) => screen.getByRole("button", { name });
const disabled = (name: string | RegExp) => (button(name) as HTMLButtonElement).disabled;

/** Stop and send's two presses: the first arms it, the second sends. */
async function stopAndSend(text: string) {
  await userEvent.click(button(`Stop and send: ${text}`));
  await userEvent.click(button(`Press again to stop the turn and send: ${text}`));
}

describe("queued messages", () => {
  it("names each action after the message it acts on, in both queues", () => {
    draw({ queue: { followUp: [REBASE], steering: [HTTPS] } });
    expect(button(`Stop and send: ${HTTPS}`)).toBeDefined();
    expect(button(`Stop and send: ${REBASE}`)).toBeDefined();
    expect(button(`Remove from the queue: ${HTTPS}`)).toBeDefined();
    expect(button(`Remove from the queue: ${REBASE}`)).toBeDefined();
  });

  it("numbers the messages in the order they reach the session, each saying when it goes", async () => {
    draw({ queue: { followUp: [REBASE], steering: [HTTPS] } });
    const rows = within(
      screen.getByRole("list", { name: "Queued and steering messages" }),
    ).getAllByRole("listitem");
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringMatching(/^1next stepUse the https remote instead\./u),
      expect.stringMatching(/^2after this turnAnd then rebase #588\./u),
    ]);
    await userEvent.hover(screen.getByText("next step"));
    expect((await screen.findByRole("tooltip")).textContent).toBe(
      "into this turn, at its next step",
    );
    await userEvent.unhover(screen.getByText("next step"));
    await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
    await userEvent.hover(screen.getByText("after this turn"));
    expect((await screen.findByRole("tooltip")).textContent).toBe("sent once this turn ends");
    expect(screen.getByText("Queue").parentElement?.textContent).toContain("2");
    expect(screen.getByText("1 of these reaches the turn at its next step")).toBeDefined();
  });

  it("asks for a second press before it stops the turn: one stray tap stops nothing", async () => {
    const deliver = vi.fn(() => Promise.resolve());
    draw({ deliver });
    await userEvent.click(button(`Stop and send: ${HTTPS}`));
    expect(deliver).not.toHaveBeenCalled();
    await userEvent.click(button(`Press again to stop the turn and send: ${HTTPS}`));
    expect(deliver).toHaveBeenCalledWith(HTTPS, "steering");
  });

  it("shows its wait while a stop-and-send runs, then sends with the queue it belongs to", async () => {
    let done: () => void = () => undefined;
    // The executor form: `web/`'s lib (ES2023) predates `Promise.withResolvers`.
    const deliver = vi.fn(
      (_message: string, _kind: keyof Queue) =>
        new Promise<void>((resolve) => {
          done = resolve;
        }),
    );
    draw({ deliver });
    await stopAndSend(HTTPS);
    expect(deliver).toHaveBeenCalledWith(HTTPS, "steering");
    expect(button(`Stop and send: ${HTTPS}`).getAttribute("aria-busy")).toBe("true");
    expect(disabled(`Stop and send: ${HTTPS}`)).toBe(true);
    expect(disabled(`Remove from the queue: ${HTTPS}`)).toBe(true);
    done();
    await waitFor(() => expect(disabled(`Stop and send: ${HTTPS}`)).toBe(false));
  });

  it("gives the button back and says why when the stop is refused", async () => {
    draw({
      deliver: () => Promise.reject(new Error("the agent host went away")),
    });
    await stopAndSend(HTTPS);
    await waitFor(() => expect(lastNotice()).toBeDefined());
    expect(lastNotice()).toMatchObject({
      body: "the agent host went away",
      kind: "error",
      title: "Couldn't stop the turn and send it",
    });
    expect(disabled(`Stop and send: ${HTTPS}`)).toBe(false);
  });

  it("shows a message of pictures alone as its thumbnails, and sends it now by Stop and send", async () => {
    const shot = { data: "c2hvdA==", mimeType: "image/png" as const, type: "image" as const };
    const plan = { data: "cGxhbg==", mimeType: "image/jpeg" as const, type: "image" as const };
    const deliver = vi.fn(() => Promise.resolve());
    draw({
      deliver,
      listed: [
        sentOf("a", { images: [shot, plan], message: "", streamingBehavior: "followUp" }, 0),
        sentOf("b", { images: [shot], message: REBASE, streamingBehavior: "followUp" }, 1),
      ],
      queue: { followUp: ["", REBASE], steering: [] },
    });
    const [alone, both] = Array.from(
      screen.getByRole("list", { name: "Queued and steering messages" }).children,
    ) as HTMLElement[];
    const thumbs = (row: HTMLElement | undefined) =>
      row === undefined
        ? []
        : Array.from(row.querySelectorAll("img")).map((img) => img.getAttribute("src"));
    expect(thumbs(alone)).toEqual([
      "data:image/png;base64,c2hvdA==",
      "data:image/jpeg;base64,cGxhbg==",
    ]);
    expect(alone?.textContent).toContain("2 images");
    expect(thumbs(both)).toEqual(["data:image/png;base64,c2hvdA=="]);
    expect(both?.textContent).toContain(REBASE);
    await stopAndSend("2 images");
    expect(deliver).toHaveBeenCalledWith("", "followUp");
  });

  it("says what Stop and send does, and that a first press waits for a second", async () => {
    draw();
    await userEvent.hover(button(`Stop and send: ${HTTPS}`));
    expect(
      await screen.findByText("Stop the running turn and send this message now (press twice)"),
    ).toBeDefined();
    await userEvent.click(button(`Stop and send: ${HTTPS}`));
    expect(screen.getByText("Press again")).toBeDefined();
  });

  it("shows a message of pictures sent from elsewhere as an image, its bytes unknown here", () => {
    draw({ queue: { followUp: [""], steering: [] } });
    expect(button("Remove from the queue: this message")).toBeDefined();
    expect(
      within(screen.getByRole("list", { name: "Queued and steering messages" })).getByText("Image"),
    ).toBeDefined();
  });

  it("removes a follow-up from its own queue", async () => {
    const { remove } = draw({
      queue: { followUp: [REBASE], steering: [] },
    });
    await userEvent.click(button(`Remove from the queue: ${REBASE}`));
    expect(remove).toHaveBeenCalledWith(REBASE, "followUp");
  });

  it("draws nothing while the agent holds no queued message", () => {
    draw({ queue: { followUp: [], steering: [] } });
    expect(screen.queryByRole("region", { name: "Queued messages" })).toBeNull();
  });
});
