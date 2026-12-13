import type { ResolvedFile } from "@overlord/api/files/resolve";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { formatCited } from "@overlord/core/chat/cite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FileOpener } from "@/features/files/links";
import { Message, Said, When } from "./Message";

/** A session's message on a page at `url`, in a chat that opens files through `open` (none: outside a chat). */
async function renderSession(
  text: string,
  url: string,
  open: ((file: ResolvedFile) => void) | null,
): Promise<void> {
  const root = createRootRoute();
  const page = createRoute({
    component: () => (
      <FileOpener value={open}>
        <Message
          session="Lead"
          entry={{ at: 1000, id: "e1", key: "assistant:1000", role: "assistant", text, ts: null }}
        />
      </FileOpener>
    ),
    getParentRoute: () => root,
    path: "/",
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: [url] }),
    routeTree: root.addChildren([page]),
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const { container } = render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await within(container).findByText(/Look/u);
}

describe("the paths in a session's message", () => {
  const A: ResolvedFile = {
    kind: "code",
    line: 3,
    path: "src/a.ts:3",
    resolved: "/p/src/a.ts",
    size: 10,
  };

  it("draws the paths overlordd resolves, asked once for all of them, as links that open the file", async () => {
    const calls = serve({ "POST /api/files/resolve": () => ({ files: [A] }) });
    const open = vi.fn();
    await renderSession("Look at src/a.ts:3 and src/gone.ts", "/?project=%2Fp", open);
    await userEvent.click(await screen.findByRole("button", { name: /src\/a\.ts:3/u }));
    expect(open).toHaveBeenCalledWith(A);
    expect(screen.getByText(/src\/gone\.ts/u).closest("button")).toBeNull();
    expect(calls.map((call) => call.body)).toEqual([
      { session: "Lead", paths: ["src/a.ts:3", "src/gone.ts"], project: "/p" },
    ]);
  });

  // The fake overlordd fails the test on any request: none of these asks.
  it("asks nothing with no project, no path, or no chat to open one in", async () => {
    await renderSession("Look at src/a.ts:3", "/", vi.fn());
    await renderSession("Look, no path here", "/?project=%2Fp", vi.fn());
    await renderSession("Look at src/a.ts:3", "/?project=%2Fp", null);
    expect(screen.queryByRole("button", { name: /src\/a\.ts/u })).toBeNull();
  });
});

describe("a sent message that cites", () => {
  it("draws each citation as its own quote, in order, each linked to its source, then the words, never the marker", () => {
    const text = formatCited(
      [
        {
          excerpt: "Approve as is?",
          source: { at: null, author: "Lead", key: "assistant:1764223920000" },
        },
        {
          excerpt: "Ship it tonight?",
          source: { at: null, author: "Lead", key: "assistant:1764223990000" },
        },
      ],
      "Yes to both",
    );
    render(
      <Message
        session="Lead"
        entry={{ at: null, id: "e1", key: "user:1", role: "user", text, ts: null }}
      />,
    );
    expect(
      screen.getAllByRole("figure").map((f) => f.querySelector("blockquote")?.textContent),
    ).toEqual(["Approve as is?", "Ship it tonight?"]);
    expect(screen.getAllByRole("button", { name: "Lead" })).toHaveLength(2);
    expect(screen.getByText("Yes to both")).toBeDefined();
    expect(document.body.textContent).not.toContain("[cite");
  });
});

describe("a sent message's chips", () => {
  it("draws the skill it invoked and the skills it names as chips, one the session lacks as a warning", async () => {
    serve({
      "GET /api/sessions/:id/commands": () => ({
        commands: [{ description: "Audit the code", name: "skill:audit", source: "skill" }],
      }),
    });
    const root = createRootRoute({
      component: () => (
        <Message
          session="Lead"
          entry={{
            at: null,
            id: "u1",
            key: "user:1",
            role: "user",
            skill: "audit",
            text: "then /skill:nope and [task C · docs-sweep · Sweep the README]",
            ts: null,
          }}
        />
      ),
    });
    const router = createRouter({
      history: createMemoryHistory({ initialEntries: ["/?project=%2Fp"] }),
      routeTree: root,
    });
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={client}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    expect(await screen.findByRole("button", { name: "skill audit" })).toBeTruthy();
    expect(await screen.findByRole("button", { name: "no such skill nope" })).toBeTruthy();
    expect(screen.getByRole("link", { name: /Sweep the README/u })).toBeTruthy();
    // Never the wire text: each chip is drawn in its place.
    expect(document.body.textContent).not.toContain("/skill:");
  });
});

describe("when a message was said", () => {
  it("marks the time machine-readable, and screen readers hear who and when however it is shown", () => {
    const at = Date.UTC(2026, 10, 27, 9, 30);
    render(<Said at={at} show="time" who="To w1" />);
    expect(document.querySelector("time")?.getAttribute("dateTime")).toBe(
      new Date(at).toISOString(),
    );
    expect(screen.getByText(/To w1/u)).toBeTruthy();
  });

  it("puts the date of a day before today in a part of its own, so a narrow event line can leave it out; today has none", () => {
    const now = Date.now();
    render(<When at={now - 3 * 86_400_000} />);
    const before = document.querySelector("time");
    expect(before?.querySelector("[data-day]")?.textContent).toMatch(/\d/u);
    expect(before?.title).not.toBe("");
    cleanup();
    render(<When at={now} />);
    expect(document.querySelector("time [data-day]")).toBeNull();
  });
});
