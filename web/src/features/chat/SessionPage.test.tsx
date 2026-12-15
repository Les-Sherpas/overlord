import type { SessionStatus } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
  useSearch,
} from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { stubMatchMedia } from "@/test/matchMedia";
import { SessionChat } from "./SessionChat";

const PROJECT = "/test/workspace";

const running: SessionStatus = {
  asks: [],
  compacting: false,
  context: null,
  main: false,
  profile: "worker",
  ready: true,
  running: true,
  session: "Ann",
  session_file: null,
  workspace: PROJECT,
  working: false,
};

let snapshot: unknown = fixture;
let entries: unknown[] = [];
let calls: Call[] = [];

beforeEach(() => {
  snapshot = fixture;
  entries = [
    { at: null, id: null, key: "assistant:1", role: "assistant", text: "On it.", ts: null },
  ];
  calls = serve({
    "POST /api/asks/:id/answer": ({ params }) => ({ id: Number(params.id), state: "answered" }),
    "GET /api/sessions": () => [],
    "GET /api/sessions/:id/commands": () => ({ commands: [] }),
    "GET /api/sessions/:id/files": () => ({ files: [] }),
    "GET /api/sessions/:id/status": () => running,
    "GET /api/sessions/:id/thinking": () => ({
      current: "low",
      levels: ["off", "low"],
      model: null,
    }),
    "GET /api/sessions/:id/transcript": () => ({
      entries,
      above: 0,
      before: null,
      lines: 0,
      next: "0",
      reset: null,
      session: "/sessions/ann.jsonl",
    }),
    "GET /api/settings": () => ({ rows: [], sections: [], tabs: [] }),
    "GET /api/snapshot": () => snapshot,
  });
});

/** Ann's page, as `/sessions/$name` draws it, and the Tasks page its task links open. */
function renderPage() {
  const root = createRootRoute();
  const page = createRoute({
    component: () => (
      <SidebarProvider>
        <SessionChat project={PROJECT} session="Ann" />
      </SidebarProvider>
    ),
    getParentRoute: () => root,
    path: "/sessions/$name",
  });
  const tasks = createRoute({
    component: function Tasks() {
      const { task } = useSearch({ strict: false });
      return <p>The panel of {task}</p>;
    },
    getParentRoute: () => root,
    path: "/tasks",
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: [`/sessions/Ann?project=${PROJECT}`] }),
    routeTree: root.addChildren([page, tasks]),
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

/** Opens the "Needs you" bar over the message box, folded by default (DESIGN.md rule one), and returns its band. */
async function openNeedsYou(): Promise<HTMLElement> {
  const bar = await screen.findByRole("button", { name: /^Needs you: 1 ask\. Show/u });
  await userEvent.click(bar);
  return screen.getByRole("region", { name: "Needs you" });
}

describe("a worker's page", () => {
  it("draws its question that no card holds behind the bar over the message box, answered there in one tap", async () => {
    renderPage();
    const band = await openNeedsYou();
    expect(band.textContent).toContain("Ship it?");
    // The header says who it waits on.
    expect(screen.getByRole("button", { name: /Waits on you/u })).toBeTruthy();
    await userEvent.click(within(band).getByRole("button", { name: "Answer Ann: Yes" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({ path: "/api/asks/1/answer" }),
    );
    // The row leaves with the next snapshot: the focus is on the message box by then, never lost to the page.
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("combobox", { name: "Message" })),
    );
  });

  it("is itself the button that opens its question over the message box, beside no Open of its own", async () => {
    renderPage();
    const band = await openNeedsYou();
    expect(within(band).queryByRole("button", { name: /^Open Ann's ask/u })).toBeNull();
    await userEvent.click(within(band).getByRole("button", { name: /Ship it\?/u }));
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });

  it("explains its state on a tap: the word, its profile, what its task waits on, and that the chat is not live", async () => {
    snapshot = { ...fixture, asks: [] };
    renderPage();
    await screen.findByText("On it.");
    await userEvent.click(await screen.findByRole("button", { name: /Waiting/u }));
    const shown = (await screen.findByText(/Ask Ann where it stands/u)).closest(
      "[data-slot=popover-content]",
    );
    expect(shown?.textContent).toContain("Waiting · Worker");
    expect(shown?.textContent).toContain("Waiting on: unknown");
    expect(shown?.textContent).toContain("may be behind what the session said");
    await userEvent.click(
      within(shown as HTMLElement).getByRole("link", { name: /Fix the login redirect/u }),
    );
    expect(await screen.findByText("The panel of fix-login")).toBeTruthy();
  });

  it("on a phone names its task under its name and leads back to it", async () => {
    stubMatchMedia(true);
    snapshot = { ...fixture, asks: [] };
    renderPage();
    const heading = await screen.findByRole("heading", { name: /^Ann/u });
    // The title block explains the state, as the chip does; the task is a link inside, and the chevron goes back to it.
    expect(within(heading).queryByRole("link")).toBeNull();
    const block = within(heading).getByRole("button");
    expect(block.textContent).toBe("AnnFix the login redirect#B");
    await userEvent.click(block);
    expect(
      within(await screen.findByRole("dialog")).getByRole("link", {
        name: /Fix the login redirect/u,
      }),
    ).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await userEvent.click(
      screen.getByRole("button", { name: "Back to task Fix the login redirect" }),
    );
    expect(await screen.findByText("The panel of fix-login")).toBeTruthy();
  });

  it("says, empty, where its work comes from and that a message goes straight to it", async () => {
    entries = [];
    snapshot = { ...fixture, asks: [] };
    renderPage();
    expect((await screen.findByText(/Its work comes from the lead/u)).textContent).toContain(
      "a message you write below goes straight to Ann",
    );
  });
});
