// @vitest-environment jsdom
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { describe, expect, it } from "vitest";
import { useTicketFromMessage } from "./useTicketFromMessage";

const TICKET = {
  id: "7",
  slug: "t",
  title: "Fold",
  body: "",
  session: "Zed",
  pane: null,
  home: null,
  tab: null,
  level: "NONE",
  repo: null,
  worktree: null,
  project: null,
  follows: null,
  branch: null,
  created: "2027-01-15T08:00:00Z",
  closed: null,
};

describe("useTicketFromMessage", () => {
  it("answers the dispatched ticket, and fails with the daemon's refusal", async () => {
    let refuse = false;
    serve({
      "POST /api/sessions/:id/ticket-from-message": () =>
        refuse
          ? Response.json({ error: "a ticket needs a title" }, { status: 409 })
          : { session: "Zed", started: true, subject: TICKET },
    });
    const client = new QueryClient();
    const wrapper = ({ children }: { children: ReactNode }) =>
      createElement(QueryClientProvider, { client }, children);
    const { result } = renderHook(() => useTicketFromMessage("/p", "Ann"), { wrapper });
    const body = { author: "user", entry_key: "k", text: "x", title: "t" };
    await act(async () => {
      await result.current.mutateAsync(body);
    });
    await waitFor(() => expect(result.current.data).toMatchObject({ session: "Zed" }));
    refuse = true;
    await act(async () => {
      await result.current.mutateAsync(body).catch(() => undefined);
    });
    await waitFor(() => expect(result.current.isError).toBe(true));
  });
});
