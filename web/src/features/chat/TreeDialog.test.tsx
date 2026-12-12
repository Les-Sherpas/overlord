import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { TreeDialog } from "./TreeDialog";

/** A message node; its role from its id: `u…` a user's, `a…` the assistant's. */
function turn(id: string, parentId: string | null, at: number, text: string) {
  const role = id.startsWith("u") ? "user" : "assistant";
  return { id, message: { content: text, role, timestamp: at }, parentId };
}

/** A question, its answer, a follow-up and its answer, the session at the last one. */
const TREE = {
  leafId: "a2",
  nodes: [
    turn("u1", null, 1, "first question"),
    turn("a1", "u1", 2, "an answer"),
    turn("u2", "a1", 3, "a follow-up"),
    turn("a2", "u2", 4, "the last answer"),
  ],
};

let calls: Call[] = [];
/** What overlordd answers a rewind to the entry: by default the agent hands a user message's text back, others none. */
let navigated: (entryId: unknown) => unknown;

beforeEach(() => {
  navigated = (entryId) =>
    entryId === "u2" ? { cancelled: false, editorText: "a follow-up" } : { cancelled: false };
  calls = serve({
    "GET /api/sessions/:id/tree": () => TREE,
    "POST /api/sessions/:id/tree/navigate": ({ body }) =>
      navigated(
        typeof body === "object" && body !== null && "entryId" in body ? body.entryId : null,
      ),
  });
});

function draw() {
  const onOpenChange = vi.fn<(open: boolean) => void>();
  const onEditorText = vi.fn<(text: string) => void>();
  const onRewound = vi.fn<() => void>();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <TreeDialog
        onEditorText={onEditorText}
        onOpenChange={onOpenChange}
        onRewound={onRewound}
        open={true}
        project="/test/workspace"
        session="q"
      />
    </QueryClientProvider>,
  );
  return { onEditorText, onOpenChange, onRewound };
}

const navigations = () =>
  calls.filter((c) => c.method === "POST" && c.path === "/api/sessions/q/tree/navigate");

describe("the rewind dialog", () => {
  it("lists the newest message first", async () => {
    draw();
    const rows = await screen.findAllByRole("button", { name: /question|answer|follow-up/u });
    expect(rows.map((r) => r.textContent)).toEqual([
      expect.stringContaining("the last answer"),
      expect.stringContaining("a follow-up"),
      expect.stringContaining("an answer"),
      expect.stringContaining("first question"),
    ]);
  });

  it("rewinds to a row in one click, then closes", async () => {
    const { onEditorText, onOpenChange, onRewound } = draw();
    await userEvent.click(await screen.findByRole("button", { name: /an answer/u }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(navigations().map((c) => c.body)).toEqual([{ entryId: "a1" }]);
    expect(onRewound).toHaveBeenCalledTimes(1);
    expect(onEditorText).not.toHaveBeenCalled();
  });

  it("hands a user message's text back to the composer", async () => {
    const { onEditorText, onOpenChange } = draw();
    await userEvent.click(await screen.findByRole("button", { name: /a follow-up/u }));
    await waitFor(() => expect(onEditorText).toHaveBeenCalledWith("a follow-up"));
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(navigations().map((c) => c.body)).toEqual([{ entryId: "u2" }]);
  });

  it("closes on the latest row without moving the session", async () => {
    const { onOpenChange, onRewound } = draw();
    await userEvent.click(await screen.findByRole("button", { name: /the last answer/u }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(navigations()).toEqual([]);
    expect(onRewound).not.toHaveBeenCalled();
  });

  it("stays open and hands nothing back when the agent cancels the rewind, and says so", async () => {
    navigated = () => ({ cancelled: true, editorText: "a follow-up" });
    const { onEditorText, onOpenChange, onRewound } = draw();
    await userEvent.click(await screen.findByRole("button", { name: /a follow-up/u }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "The rewind was cancelled; the conversation is unchanged.",
    );
    expect(onRewound).not.toHaveBeenCalled();
    expect(onEditorText).not.toHaveBeenCalled();
    expect(onOpenChange).not.toHaveBeenCalled();
  });

  it("stays open with overlordd's reason when the rewind is refused", async () => {
    navigated = () => Response.json({ error: "the session is busy" }, { status: 409 });
    const { onEditorText, onOpenChange, onRewound } = draw();
    await userEvent.click(await screen.findByRole("button", { name: /an answer/u }));
    expect((await screen.findByRole("alert")).textContent).toContain("the session is busy");
    expect(onRewound).not.toHaveBeenCalled();
    expect(onEditorText).not.toHaveBeenCalled();
    expect(onOpenChange).not.toHaveBeenCalled();
  });
});
