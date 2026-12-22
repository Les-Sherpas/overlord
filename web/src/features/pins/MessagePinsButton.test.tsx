import type { MessagePin } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { type ComponentProps, type ReactNode, useState } from "react";
import { beforeEach, describe, expect, it } from "vitest";
import { DockProvider } from "@/features/dock/DockProvider";
import { lensDocumentOf } from "@/test/lensFrame";
import { MESSAGE_PINS } from "./fixtures";
import { MessagePinsButton } from "./MessagePinsButton";
import { PinMessageButton } from "./PinMessageButton";
import { PinnedLens } from "./PinnedLens";

const PROJECT = "/test/workspace";

let pins: readonly MessagePin[] = MESSAGE_PINS;
let calls: Call[] = [];

beforeEach(() => {
  window.localStorage.clear();
  pins = MESSAGE_PINS;
  calls = serve({
    "GET /api/approvals": () => ({ approvals: [] }),
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "GET /api/message-pins": () => pins,
    "GET /api/snapshot": () => fixture,
    "POST /api/message-pins": ({ body }) => ({
      ...(body as object),
      id: "mp-new",
      lens_id: null,
      pinned_ts: 1,
    }),
    "POST /api/message-pins/:id/unpin": () => ({ removed: true }),
  });
});

function renderIn(ui: ReactNode) {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        {ui}
      </DockProvider>
    ),
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <RouterProvider
        router={createRouter({
          history: createMemoryHistory({ initialEntries: ["/"] }),
          routeTree: root,
        })}
      />
    </QueryClientProvider>,
  );
}

function Transcript({ entry }: { entry: ComponentProps<typeof PinMessageButton> }) {
  const [show, setShow] = useState(true);
  return (
    <>
      <MessagePinsButton />
      <button onClick={() => setShow(!show)} type="button">
        {show ? "Leave transcript" : "Return to transcript"}
      </button>
      {show ? <PinMessageButton {...entry} /> : null}
    </>
  );
}

async function openList() {
  await userEvent.click(await screen.findByRole("button", { name: /pins$/u }));
  return await screen.findByRole("dialog", { name: "Pins" });
}

describe("the Pins button", () => {
  it("counts the pins", async () => {
    renderIn(<MessagePinsButton />);
    const button = await screen.findByRole("button", { name: "3 pins" });
    expect(button.textContent).toBe("3");
  });

  it("is hidden while nothing is pinned", async () => {
    pins = [];
    renderIn(<MessagePinsButton />);
    await waitFor(() => expect(calls.some((c) => c.path === "/api/message-pins")).toBe(true));
    expect(screen.queryByRole("button", { name: /pins?$/u })).toBeNull();
  });

  it("lists the pins in the order the server keeps them, each with its text and session", async () => {
    renderIn(<MessagePinsButton />);
    const list = await openList();
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((r) => r.querySelector("p")?.textContent)).toEqual(
      MESSAGE_PINS.map((p) => p.text),
    );
    expect(rows[0]?.textContent).toContain("You in billing-v2");
    expect(rows[1]?.textContent).toContain("Ann");
  });

  it("draws a pin's lens under its row when the parent gives a renderer", async () => {
    renderIn(<MessagePinsButton renderLens={(id) => <span data-testid="lens">{id}</span>} />);
    const list = await openList();
    expect(within(list).getByTestId("lens").textContent).toBe("lens-cost-table");
  });

  it("keeps a pinned lens live in the dropdown: its frame is read by id", async () => {
    const lens = {
      actions: [],
      question: null,
      html: "<p>Costs</p>",
      id: "lens-cost-table",
      placement: "chat",
      script: null,
      session: "hotfix-login",
      set_by: "Cy",
      set_ts: 1,
      created_ts: 1,
      template: null,
      title: "Costs",
    };
    serve({
      "GET /api/approvals": () => ({ approvals: [] }),
      "GET /api/lenses/:id": () => lens,
      "GET /api/message-pins": () => pins,
      "GET /api/node-approvals": () => ({ approvals: [] }),
      "GET /api/snapshot": () => fixture,
    });
    renderIn(
      <MessagePinsButton renderLens={(id, project) => <PinnedLens id={id} project={project} />} />,
    );
    const list = await openList();
    const frame = await waitFor(() => {
      const found = list.querySelector("iframe");
      expect(found).not.toBeNull();
      return found as HTMLIFrameElement;
    });
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(frame.getAttribute("title")).toBe("Costs");
    expect(lensDocumentOf(frame)).toContain("<p>Costs</p>");
  });

  it("unpins a row through its route", async () => {
    renderIn(<MessagePinsButton />);
    const list = await openList();
    await userEvent.click(within(list).getAllByRole("button", { name: "Unpin" })[1] as HTMLElement);
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/message-pins/mp-2/unpin",
        query: { project: PROJECT },
      }),
    );
  });
});

describe("the pin toggle on a message", () => {
  const message = {
    at: 1_000,
    author: "Ann",
    entryKey: "k-reply-2",
    session: "billing-v2",
    text: "Yes: the numbering stays.",
  };

  it("pins an unpinned message with the message as the panel read it", async () => {
    pins = [];
    renderIn(
      <PinMessageButton
        at={message.at}
        author={message.author}
        entryKey={message.entryKey}
        session={message.session}
        text={message.text}
      />,
    );
    await userEvent.click(await screen.findByRole("button", { name: "Pin this message" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: {
          author: "Ann",
          entry_key: "k-reply-2",
          said_ts: 1_000,
          session: "billing-v2",
          text: "Yes: the numbering stays.",
        },
        path: "/api/message-pins",
        query: { project: PROJECT },
      }),
    );
  });

  it("keeps a pending pin disabled across a transcript remount until it has a server ID", async () => {
    let finishPin: (pin: MessagePin) => void = () => {
      throw new Error("The pin request has no response resolver");
    };
    const pending = new Promise<MessagePin>((resolve) => {
      finishPin = resolve;
    });
    pins = [];
    calls = serve({
      "GET /api/message-pins": () => pins,
      "GET /api/snapshot": () => fixture,
      "POST /api/message-pins": () => pending,
      "POST /api/message-pins/:id/unpin": ({ params: { id } }) => {
        pins = pins.filter((pin) => pin.id !== id);
        return { removed: true };
      },
    });
    renderIn(<Transcript entry={message} />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Pin this message" }));

    await waitFor(() => expect(calls.some((call) => call.method === "POST")).toBe(true));
    await user.click(screen.getByRole("button", { name: "Leave transcript" }));
    expect(screen.queryByRole("button", { name: "Pinning this message" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Return to transcript" }));

    expect(screen.queryByRole("button", { name: /pins?$/u })).toBeNull();
    expect(screen.queryByRole("button", { name: "Unpin this message" })).toBeNull();
    const pendingButton = screen.getByRole<HTMLButtonElement>("button", {
      name: "Pinning this message",
    });
    expect(pendingButton.disabled).toBe(true);
    await user.click(pendingButton);

    const saved: MessagePin = {
      author: message.author,
      entry_key: message.entryKey,
      id: "mp-saved",
      lens_id: null,
      pinned_ts: 1,
      said_ts: message.at,
      session: message.session,
      text: message.text,
    };
    pins = [saved];
    finishPin(saved);
    await screen.findByRole("button", { name: "1 pin" });
    await user.click(await screen.findByRole("button", { name: "Unpin this message" }));
    await screen.findByRole("button", { name: "Pin this message" });
    expect(calls.filter((call) => call.method === "POST").map((call) => call.path)).toEqual([
      "/api/message-pins",
      "/api/message-pins/mp-saved/unpin",
    ]);
  });

  it.each([{ order: [0, 2, 1] }, { order: [1, 2, 0] }])(
    "orders overlapping confirmations ($order) by server time and ID despite delayed reads",
    async ({ order }) => {
      const incoming = [
        { id: "mp-zaaaaaaa", text: "First in server order", time: 20 },
        { id: "mp-7aaaaaaa", text: "Second in server order", time: 20 },
        { id: "mp-aaaaaaaa", text: "Last in server order", time: 10 },
      ];
      const reps = incoming.map(() => {
        let resolve: (pin: MessagePin) => void = () => {
          throw new Error("Missing pin response resolver");
        };
        const promise = new Promise<MessagePin>((reply) => {
          resolve = reply;
        });
        return { promise, resolve };
      });
      let requests = 0;
      let read = false;
      const pending = new Promise<readonly MessagePin[]>(() => {});
      calls = serve({
        "GET /api/message-pins": () => {
          if (read) {
            return pending;
          }
          read = true;
          return [];
        },
        "GET /api/snapshot": () => fixture,
        "POST /api/message-pins": () => reps[requests++]?.promise,
      });
      renderIn(
        <>
          <MessagePinsButton />
          {incoming.map(({ id, text }) => (
            <section aria-label={text} key={id}>
              <PinMessageButton {...message} entryKey={id} text={text} />
            </section>
          ))}
        </>,
      );
      const user = userEvent.setup();
      for (const { text } of incoming) {
        const row = await screen.findByRole("region", { name: text });
        await user.click(within(row).getByRole("button", { name: "Pin this message" }));
      }
      await waitFor(() => expect(requests).toBe(3));
      for (const [count, index] of order.entries()) {
        const saved = incoming[index];
        const rep = reps[index];
        if (saved === undefined || rep === undefined) {
          throw new Error("Missing synthetic pin");
        }
        rep.resolve({
          author: message.author,
          entry_key: saved.id,
          id: saved.id,
          lens_id: null,
          pinned_ts: saved.time,
          said_ts: message.at,
          session: message.session,
          text: saved.text,
        });
        await screen.findByRole("button", { name: count === 0 ? "1 pin" : `${count + 1} pins` });
      }
      const list = await openList();
      expect(
        within(list)
          .getAllByRole("listitem")
          .map((row) => row.querySelector("p")?.textContent),
      ).toEqual(incoming.map(({ text }) => text));
    },
  );

  it("unpins a pinned message through its pin's id", async () => {
    renderIn(
      <PinMessageButton
        at={message.at}
        author={message.author}
        entryKey={message.entryKey}
        session={message.session}
        text={message.text}
      />,
    );
    const button = await screen.findByRole("button", { name: "Unpin this message" });
    expect(button.getAttribute("aria-pressed")).toBe("true");
    await userEvent.click(button);
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/message-pins/mp-2/unpin",
      }),
    );
  });
});
