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

  it("numbers the messages in the order they reach the session, each saying when it goes", () => {
    draw({ queue: { followUp: [REBASE], steering: [HTTPS] } });
    const rows = within(
      screen.getByRole("list", { name: "Queued and steering messages" }),
    ).getAllByRole("listitem");
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringMatching(/^1next stepUse the https remote instead\./u),
      expect.stringMatching(/^2after this turnAnd then rebase #588\./u),
    ]);
    expect(screen.getByTitle("into this turn, at its next step")).toBeDefined();
    expect(screen.getByTitle("sent once this turn ends")).toBeDefined();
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
