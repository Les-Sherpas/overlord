import type { Snapshot } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { Stopped } from "./Stopped";

const PROJECT = "/test/workspace";
/** The fixture with Bob's session ended. */
const BOB_DOWN = snapshotOf({
  ...fixture,
  status: {
    ...fixture.status,
    sessions: fixture.status.sessions.map((a) =>
      a.name === "Bob" ? { ...a, pane_gone: true } : a,
    ),
  },
});

let calls: Call[] = [];

beforeEach(() => {
  calls = serve({
    "POST /api/sessions/:id/prompt": ({ params }) => ({ prompted: true, session: params.id }),
  });
});

function renderStopped(session: string, panel: Snapshot | undefined) {
  const root = createRootRoute({
    component: () => <Stopped session={session} panel={panel} project={PROJECT} />,
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

describe("a stopped session's chat warning", () => {
  it("gives the strip's reason and the banner's remedy, asking the main session to restart it", async () => {
    renderStopped("Bob", BOB_DOWN);
    expect(await screen.findByText("Bob stopped")).toBeTruthy();
    expect(
      screen.getByText("Its session ended, so it takes no work and answers no messages."),
    ).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Ask the lead to restart Bob…" }));
    await userEvent.click(await screen.findByRole("button", { name: "Ask" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { message: "Bob stopped: its session ended. Restart it." },
        path: "/api/sessions/Lead/prompt",
      }),
    );
  });

  it.each([
    { directory: "workspace", panel: BOB_DOWN },
    {
      directory: "studio",
      panel: {
        ...BOB_DOWN,
        vocab: { ...BOB_DOWN.vocab, workspace: { one: "studio", many: "studios" } },
      },
    },
  ])(
    "guides the user to resume the lead's conversation from the $directory directory",
    async ({ directory, panel }) => {
      renderStopped("Lead", panel);
      expect(await screen.findByText("Lead stopped")).toBeTruthy();
      expect(screen.getByText(/Settings → Roles → Lead → Model/u)).toBeTruthy();
      const restart = screen.getByText("overlord main restart");
      expect(restart.parentElement?.textContent).toContain(
        `To resume this conversation, run overlord main restart from the ${directory} directory on the Overlord host.`,
      );
      expect(screen.queryByText("overlord restart --model <model>")).toBeNull();
      expect(screen.queryByRole("button", { name: /^Ask the lead/u })).toBeNull();
    },
  );

  it("says only that its session is not running before the snapshot is read", async () => {
    renderStopped("Bob", undefined);
    expect(
      await screen.findByText(
        "Its session is not running, so it takes no work and answers no messages.",
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });
});
