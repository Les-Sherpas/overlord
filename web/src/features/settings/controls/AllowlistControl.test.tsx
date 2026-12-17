import { client } from "@overlord/api/client/client.gen";
import type { Allowlist, SettingRow } from "@overlord/api/client/types.gen";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { z } from "zod";
import { Row } from "../Row";

const ROW: SettingRow = {
  applies: "live",
  changed: false,
  control: { k: "allowlist", source: "whatsapp" },
  id: "scout.whatsapp",
  label: "WhatsApp allowlist",
  note: "The chats its scout reads.",
  part: "Scouts",
  section: "Integrations",
  set: ["config", "set"],
  source: "scout.json",
  value: "1 chats",
  visible: true,
};

/** overlordd's scout.json and the WhatsApp store, as the fake answers them. */
let listed: Record<string, string>;
let store: { id: string; label: string }[];
let storeError: string | null;
/** While set, the chats cannot be read at all: overlordd answers a read with this refusal. */
let readRefusal: string | null;
let writes: string[];
/** While set, a read of the chats waits on it: a re-read still in flight. */
let held: Promise<void> | null;

async function fakeOverlordd(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const request = new Request(input, init);
  const url = new URL(request.url);
  if (request.method === "GET" && url.pathname.startsWith("/api/settings/allowlists/")) {
    await held;
    if (readRefusal !== null) {
      return Response.json({ error: readRefusal }, { status: 503 });
    }
    const body: Allowlist = {
      available: store.filter((c) => !(c.id in listed)),
      error: storeError,
      selected: Object.entries(listed).map(([id, label]) => ({ id, label })),
    };
    return Response.json(body);
  }
  if (request.method === "PUT" && url.pathname.startsWith("/api/settings/scout.")) {
    const { value } = z.object({ value: z.string() }).parse(await request.json());
    writes.push(value);
    const [op = "", ...label] = value.split(" ");
    if (op.startsWith("+")) {
      listed[op.slice(1)] = label.join(" ");
    } else {
      delete listed[op.slice(1)];
    }
    return Response.json({ ...ROW, value: `${Object.keys(listed).length} chats` });
  }
  return Response.json({ error: "unexpected" }, { status: 404 });
}

beforeEach(() => {
  listed = { "1@s.whatsapp.net": "Mum" };
  store = [
    { id: "1@s.whatsapp.net", label: "Mum" },
    { id: "2@s.whatsapp.net", label: "Dad" },
    { id: "3@g.us", label: "Climbing club" },
  ];
  storeError = null;
  readRefusal = null;
  writes = [];
  held = null;
  client.setConfig({ baseUrl: "http://workspace.test", fetch: fakeOverlordd });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <ul>
        <Row project="/perso/workspace" row={ROW} />
      </ul>
    </QueryClientProvider>,
  );
});

afterEach(cleanup);

const field = () => screen.getByRole("combobox", { name: "WhatsApp allowlist" });

describe("an allowlist row", () => {
  it("shows its chats by name, and its ✕ drops one", async () => {
    await userEvent.click(await screen.findByRole("button", { name: "Remove Mum" }));
    await waitFor(() => expect(writes).toEqual(["-1@s.whatsapp.net"]));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Remove Mum" })).toBeNull());
  });

  it("searches the store's other chats, and a pick adds it under its name", async () => {
    await screen.findByRole("button", { name: "Remove Mum" });
    await userEvent.type(field(), "club");
    const list = await screen.findByRole("listbox");
    expect(within(list).queryByText("Dad")).toBeNull();
    expect(within(list).queryByText("Mum")).toBeNull();
    await userEvent.click(within(list).getByText("Climbing club"));
    await waitFor(() => expect(writes).toEqual(["+3@g.us Climbing club"]));
    expect(await screen.findByRole("button", { name: "Remove Climbing club" })).toBeTruthy();
  });

  it("adds a chat the store does not list as typed, its id then its label", async () => {
    await screen.findByRole("button", { name: "Remove Mum" });
    await userEvent.type(field(), "9@s.whatsapp.net Auntie");
    await userEvent.click(await screen.findByText("Add “9@s.whatsapp.net Auntie”"));
    await waitFor(() => expect(writes).toEqual(["+9@s.whatsapp.net Auntie"]));
  });

  it("takes no pick while its chats are read again, and says so by being disabled", async () => {
    cleanup();
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <ul>
          <Row project="/perso/workspace" row={ROW} />
        </ul>
      </QueryClientProvider>,
    );
    await screen.findByRole("button", { name: "Remove Mum" });
    expect(field()).toHaveProperty("disabled", false);
    let release: () => void = () => undefined;
    // The client lib stops before ES2024's `Promise.withResolvers`.
    held = new Promise((done) => {
      release = done;
    });
    void queryClient.invalidateQueries();
    await waitFor(() => expect(field()).toHaveProperty("disabled", true));
    release();
    await waitFor(() => expect(field()).toHaveProperty("disabled", false));
    expect(writes).toEqual([]);
  });

  it("keeps its chats when the store cannot be read, and says how to add one by hand", async () => {
    cleanup();
    storeError = "whatsapp server down";
    render(
      <QueryClientProvider client={new QueryClient()}>
        <ul>
          <Row project="/perso/workspace" row={ROW} />
        </ul>
      </QueryClientProvider>,
    );
    expect(
      await screen.findByText(
        "Can't list the chats (whatsapp server down): type a chat id to add one.",
      ),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Remove Mum" })).toBeTruthy();
  });

  describe("of a Slack workspace", () => {
    const SLACK: SettingRow = {
      ...ROW,
      control: { k: "allowlist", source: "slack" },
      id: "scout.slack",
      label: "Slack allowlist",
    };
    const show = () => {
      cleanup();
      render(
        <QueryClientProvider
          client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
        >
          <ul>
            <Row project="/perso/workspace" row={SLACK} />
          </ul>
        </QueryClientProvider>,
      );
    };

    it("adds a channel typed with its #, by its bare name and no label", async () => {
      listed = {};
      store = [];
      show();
      const box = await screen.findByRole("combobox", { name: "Slack allowlist" });
      await waitFor(() => expect(box).toHaveProperty("placeholder", "Add channels…"));
      await waitFor(() => expect(box).toHaveProperty("disabled", false));
      await userEvent.type(box, "#general");
      await userEvent.click(await screen.findByText("Add “#general”"));
      await waitFor(() => expect(writes).toEqual(["+general"]));
    });

    it("says why when the channels cannot be read at all", async () => {
      readRefusal = "slack is not connected";
      show();
      expect(await screen.findByText("slack is not connected")).toBeTruthy();
    });
  });
});
