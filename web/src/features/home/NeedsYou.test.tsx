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
import { beforeEach, describe, expect, it } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { lastNotice } from "@/test/notices";
import { NeedsYou } from "./NeedsYou";

const PROJECT = "/test/workspace";
/** The fixture with no ask and no stopped session: only its new todos, which the strip leaves to the Brief and the rail. */
const QUIET = { ...fixture, asks: [] };
/** The fixture with Bob's session ended: a stopped session, whose chat answers nothing. */
const BOB_DOWN = {
  ...fixture,
  status: {
    ...fixture.status,
    sessions: fixture.status.sessions.map((a) =>
      a.name === "Bob" ? { ...a, pane_gone: true } : a,
    ),
  },
};
/** The fixture with Bob's current ticket stalled, the alert saying `detail`. */
function bobStalled(detail: string) {
  return {
    ...fixture,
    table: {
      ...fixture.table,
      subjects: fixture.table.subjects.map((s) =>
        s.id === "D" ? { ...s, alerts: [{ detail, kind: "stall", since: null }] } : s,
      ),
    },
  };
}

let snapshot: unknown = fixture;
let calls: Call[] = [];
/** What `POST /api/asks/:id/answer` refuses with (a 409), or null while it answers. */
let refusal: string | null = null;

beforeEach(() => {
  snapshot = fixture;
  refusal = null;
  calls = serve({
    "GET /api/snapshot": () => snapshot,
    "POST /api/sessions/:id/prompt": ({ params }) => ({ prompted: true, session: params.id }),
    "POST /api/asks/:id/answer": ({ params }) =>
      refusal === null
        ? { id: Number(params.id), state: "answered" }
        : Response.json({ error: refusal }, { status: 409 }),
  });
});

function renderStrip() {
  const root = createRootRoute({
    component: () => (
      <div id="page">
        <h1 tabIndex={-1}>Main</h1>
        <NeedsYou project={PROJECT} />
      </div>
    ),
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

describe("the home's Needs you strip", () => {
  it("lists the open ask and the stopped session, one row each, and never the new todos", async () => {
    snapshot = BOB_DOWN;
    renderStrip();
    const strip = await screen.findByRole("region", { name: "Needs you" });
    const rows = within(strip).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    const [session, ask] = rows;
    expect(ask?.textContent).toMatch(/Ann.*Ship it\?/u);
    expect(within(ask ?? strip).getByRole("button", { name: "Answer Ann: Yes" })).toBeTruthy();
    expect(within(ask ?? strip).getByRole("button", { name: "Answer Ann: No" })).toBeTruthy();
    expect(within(session ?? strip).getByText("Stopped")).toBeTruthy();
    // The name is the row's one way to the session: no second link to the same place.
    const links = within(session ?? strip).getAllByRole("link");
    expect(links.map((l) => l.textContent)).toEqual(["Bob"]);
    expect(links[0]?.getAttribute("href")).toMatch(/^\/sessions\/Bob\?/u);
    expect(within(strip).queryByRole("link", { name: "Open Inbox" })).toBeNull();
    expect(calls.some((c) => c.path === "/api/todos")).toBe(false);
  });

  it("lists a stalled session last, after the asks: its name links to its chat, beside why it stalled", async () => {
    snapshot = bobStalled("no turn for 45 min");
    renderStrip();
    const strip = await screen.findByRole("region", { name: "Needs you" });
    const rows = within(strip).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    const [ask, bob] = rows;
    expect(ask?.textContent).toMatch(/Ann.*Ship it\?/u);
    expect(within(bob ?? strip).getByText("Stalled")).toBeTruthy();
    expect(within(bob ?? strip).getByText("No turn for 45 min")).toBeTruthy();
    const links = within(bob ?? strip).getAllByRole("link");
    expect(links.map((l) => l.textContent)).toEqual(["Bob"]);
    expect(links[0]?.getAttribute("href")).toMatch(/^\/sessions\/Bob\?/u);
  });

  it("names the stalled session's ticket when its alert gives no reason", async () => {
    snapshot = bobStalled("");
    renderStrip();
    const strip = await screen.findByRole("region", { name: "Needs you" });
    const bob = (await within(strip).findByText("Bob")).closest("li");
    if (bob === null) {
      throw new Error("Bob has no row");
    }
    expect(within(bob).getByText("Bust the asset cache")).toBeTruthy();
  });

  it("offers a stopped session the Sessions panel's banner's restart, asking the main session, never its dead chat", async () => {
    snapshot = BOB_DOWN;
    renderStrip();
    const strip = await screen.findByRole("region", { name: "Needs you" });
    const bob = (await within(strip).findByText("Bob")).closest("li");
    if (bob === null) {
      throw new Error("Bob has no row");
    }
    expect(within(bob).getByText("Its session ended")).toBeTruthy();
    expect(
      within(bob)
        .getAllByRole("link")
        .map((l) => l.textContent),
    ).toEqual(["Bob"]);
    expect(within(bob).queryByRole("link", { name: "Open chat" })).toBeNull();
    // The verb alone shows, so it never truncates; its name keeps the whole sentence.
    const restart = within(bob).getByRole("button", { name: "Ask the lead to restart Bob…" });
    expect(restart.textContent).toBe("Restart Bob");
    await userEvent.click(restart);
    await userEvent.click(await screen.findByRole("button", { name: "Ask" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { message: "Bob stopped: its session ended. Restart it." },
        path: "/api/sessions/Lead/prompt",
      }),
    );
    expect(screen.getByText("Bob stopped · 1 ask")).toBeTruthy();
  });

  it("answers a plain choice in one tap, sending the form's reply", async () => {
    renderStrip();
    await userEvent.click(await screen.findByRole("button", { name: "Answer Ann: Yes" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { data: { go: "yes" } },
        path: "/api/asks/1/answer",
      }),
    );
  });

  it("puts the focus on the page's heading once a one-tap answer went, the row that held it about to leave", async () => {
    renderStrip();
    await userEvent.click(await screen.findByRole("button", { name: "Answer Ann: Yes" }));
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("heading", { name: "Main" })),
    );
  });

  it("keeps the focus on the button when the answer was refused: the owner tries again from there", async () => {
    refusal = "Ann's session is gone";
    renderStrip();
    const yes = await screen.findByRole("button", { name: "Answer Ann: Yes" });
    await userEvent.click(yes);
    await screen.findByRole("alert");
    expect(document.activeElement).toBe(yes);
  });

  it("says why a one-tap answer was refused beside its buttons, not in a toast and the bell", async () => {
    refusal = "Ann's session is gone";
    renderStrip();
    await userEvent.click(await screen.findByRole("button", { name: "Answer Ann: Yes" }));
    const said = await screen.findByRole("alert");
    expect(said.textContent).toBe(
      "Couldn't send “Yes”: The server took the reply but could not pass it on to Ann (Ann's session is gone), so Ann's ask closed without an answer.",
    );
    expect(lastNotice()?.kind).not.toBe("error");
    // The next tap starts over: the line goes while it is sent.
    refusal = null;
    await userEvent.click(screen.getByRole("button", { name: "Answer Ann: No" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("opens any ask in the ask dialog", async () => {
    renderStrip();
    await userEvent.click(await screen.findByRole("button", { name: "Open Ann's ask" }));
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });

  it("is loud while anything blocks: open, the first blocking row first", async () => {
    // A phone: only there does the band fold.
    stubMatchMedia(true);
    snapshot = BOB_DOWN;
    renderStrip();
    const strip = await screen.findByRole("region", { name: "Needs you" });
    const toggle = within(strip).getByRole("button", { name: "Hide what needs you" });
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    const [first] = within(strip).getAllByRole("listitem");
    expect(first?.textContent).toMatch(/^StoppedBob/u);
    await userEvent.click(toggle);
    expect(
      within(strip)
        .getByRole("button", { name: "Show what needs you" })
        .getAttribute("aria-expanded"),
    ).toBe("false");
    expect(within(strip).getByText("Bob stopped · 1 ask")).toBeTruthy();
  });

  it("draws nothing, not even its header, while only new todos wait", async () => {
    snapshot = QUIET;
    renderStrip();
    await waitFor(() => expect(calls.some((c) => c.path === "/api/snapshot")).toBe(true));
    expect(screen.queryByRole("region", { name: "Needs you" })).toBeNull();
    expect(screen.queryByText("Needs you")).toBeNull();
  });
});
