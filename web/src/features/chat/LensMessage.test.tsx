import type { Question, QuestionState } from "@overlord/api/client/types.gen";
import type { TranscriptEntry } from "@overlord/api/events";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import { LENS_ESCAPE, LENS_OPEN } from "@overlord/core/lenses/frame";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { DockProvider } from "@/features/dock/DockProvider";
import { questionLens } from "@/features/questions/fixtures";
import { lensDocumentOf } from "@/test/lensFrame";
import { LensMessage } from "./LensMessage";

const PROJECT = "/test/workspace";

const QUESTION: Question = {
  context: ["Both reviews are in."],
  id: "release",
  recommendation: "Go now.",
  reversal: "revert the tag",
  sets_going: "0.9.2 goes out",
  template: "go",
  title: "Ship the release?",
};

const lensRead = (state: QuestionState, answer: Record<string, unknown> | null = null) => ({
  ...questionLens(QUESTION, 12, { answer, state }),
  session: "Ann",
});

const infoRead = () => ({
  created_ts: 1,
  html: "<p>Ready to ship</p>",
  id: "release",
  placement: "chat",
  actions: [],
  question: null,
  script: null,
  session: "Ann",
  set_by: "Ann",
  set_ts: 1,
  template: null,
  title: "Ship the release?",
});

const entry = (call: string): TranscriptEntry & { lens: { id: string; title: string } } => ({
  at: 1_000,
  call: { id: call, name: "mcp__overlord_question" },
  id: call,
  key: `assistant:${call}`,
  lens: { id: "release", title: "Ship the release?" },
  role: "lens",
  text: "Ship the release?",
  ts: null,
});

let read: () => unknown = () => lensRead("open");
let calls: Call[] = [];

beforeEach(() => {
  window.localStorage.clear();
  read = () => lensRead("open");
  calls = serve({
    "GET /api/snapshot": () => snapshotFixture,
    "GET /api/approvals": () => ({ approvals: [] }),
    "GET /api/egress": () => ({ hosts: [], secrets: [] }),
    "GET /api/lenses/:id": () => read(),
    "GET /api/message-pins": () => [],
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "POST /api/asks/:id/answer": () => ({ ok: true }),
  });
});

function renderLens(revised = false) {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <LensMessage entry={entry("c1")} project={PROJECT} revised={revised} session="Ann" />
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

describe("a lens in the chat", () => {
  it("draws the lens live: its title as a heading line and its HTML in the sandboxed frame", async () => {
    read = infoRead;
    renderLens();
    const article = await screen.findByRole("article", { name: "Lens: Ship the release?" });
    const frame = await waitFor(() => {
      const found = article.querySelector("iframe");
      expect(found).not.toBeNull();
      return found as HTMLIFrameElement;
    });
    expect(within(article).getByRole("heading", { name: "Ship the release?" })).toBeTruthy();
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(lensDocumentOf(frame)).toContain("<p>Ready to ship</p>");
    expect(
      calls.some((c) => c.path === "/api/lenses/release" && c.query["project"] === PROJECT),
    ).toBe(true);
  });

  it("opens full screen from its button and from a plain click in the frame; Esc, the close button and back close it, and focus returns", async () => {
    read = infoRead;
    renderLens();
    const article = await screen.findByRole("article", { name: "Lens: Ship the release?" });
    const button = await within(article).findByRole("button", {
      name: "Open Ship the release? full screen",
    });
    await userEvent.click(button);
    const dialog = await screen.findByRole("dialog", { name: "Ship the release?" });
    expect(dialog.querySelector("iframe")).not.toBeNull();
    // The viewer focuses its Close, which shows its tooltip; one Escape still reaches the dialog.
    expect((await screen.findByRole("tooltip")).textContent).toMatch(/^Close/u);
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(button);

    const inline = article.querySelector("iframe") as HTMLIFrameElement;
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", { data: { kind: LENS_OPEN }, source: inline.contentWindow }),
      );
    });
    const again = await screen.findByRole("dialog", { name: "Ship the release?" });
    const inside = again.querySelector("iframe") as HTMLIFrameElement;
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", { data: { kind: LENS_ESCAPE }, source: inside.contentWindow }),
      );
    });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(button);

    await userEvent.click(button);
    await userEvent.click(await screen.findByRole("button", { name: "Close full screen" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    await userEvent.click(button);
    await screen.findByRole("dialog");
    act(() => {
      window.history.back();
    });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(button);
  });

  it("draws a question as the native card, with no frame, and answers through the ask answer route", async () => {
    renderLens();
    const article = await screen.findByRole("article", { name: "Lens: Ship the release?" });
    const go = await within(article).findByRole("button", { name: "Go" });
    expect(article.querySelector("iframe")).toBeNull();
    expect(within(article).getByText("Both reviews are in.")).toBeTruthy();
    await userEvent.click(go);
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { data: { action: "go" } },
        path: "/api/asks/12/answer",
      }),
    );
  });

  it("dismisses through the same route's decline", async () => {
    renderLens();
    await userEvent.click(await screen.findByRole("button", { name: "Dismiss…" }));
    await userEvent.click(await screen.findByRole("button", { name: "Decline" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { cancelled: true },
        path: "/api/asks/12/answer",
      }),
    );
  });

  it("disables the controls once the question is answered and says what was sent", async () => {
    read = () => lensRead("answered", { action: "hold" });
    renderLens();
    const hold = await screen.findByRole("button", { name: "Not now" });
    expect((hold as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Go" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Your answer")).toBeTruthy();
    expect(screen.getAllByText("Not now").length).toBeGreaterThan(1);
  });

  it("marks an entry a newer one of the same id replaced, and draws no frame or buttons for it", async () => {
    renderLens(true);
    expect(await screen.findByText("Replaced")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Ship it" })).toBeNull();
    expect(document.querySelector("iframe")).toBeNull();
  });

  it("says so when the lens was removed", async () => {
    read = () => Response.json({ error: "no such lens" }, { status: 404 });
    renderLens();
    expect(await screen.findByText("Lens removed")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Ship the release?" })).toBeTruthy();
    expect(document.querySelector("iframe")).toBeNull();
  });
});
