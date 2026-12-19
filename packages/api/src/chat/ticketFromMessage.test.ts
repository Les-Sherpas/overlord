import { describe, expect, it } from "vitest";
import { serve } from "../testing/fakeOverlordd";
import { ticketFromMessage } from "./ticketFromMessage";

const TICKET = {
  id: "7",
  slug: "fold-it",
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

describe("ticket from message", () => {
  it("posts the message to the source session's route under the project", async () => {
    const calls = serve({
      "POST /api/sessions/:id/ticket-from-message": () => ({
        session: "Zed",
        started: true,
        subject: TICKET,
      }),
    });
    const body = { author: "user", entry_key: "user:1", text: "Fold it", title: "Fold it" };
    const answer = await ticketFromMessage("/p", "Ann", body);
    expect(answer.data).toMatchObject({ session: "Zed", subject: { slug: "fold-it" } });
    expect(calls[0]).toMatchObject({
      body,
      method: "POST",
      path: "/api/sessions/Ann/ticket-from-message",
      query: { project: "/p" },
    });
  });
});
