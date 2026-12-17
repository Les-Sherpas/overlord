import type { AskJson } from "@overlord/api/client/types.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { clearDrafts } from "@overlord/core/asks/drafts";
import { usePanel } from "@overlord/core/panel/context";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { stubAnimate } from "@/test/animate";
import { WorkspacePage } from "./WorkspacePage";

afterEach(() => {
  cleanup();
  clearDrafts();
});

/** An ask whose form holds one text field, named `note` and labelled `label`. */
const ask = (id: number, session: string, label: string): AskJson => ({
  call: null,
  created: "2027-01-15T08:00:00Z",
  html: `<form><label>${label} <input type="text" name="note"></label></form>`,
  id,
  session,
  slug: null,
  urgent: null,
});
const ANN = ask(1, "Ann", "Ann's note");
const BOB = ask(2, "Bob", "Bob's note");

/** A row's way into the ask dialog: the panel's `answer`. */
function AnswerButton({ target }: { readonly target: AskJson }) {
  const { answer } = usePanel();
  return (
    <button onClick={() => answer(target)} type="button">
      Answer {target.session}
    </button>
  );
}

function renderPage(queue: readonly AskJson[]) {
  serve({
    "POST /api/asks/:id/answer": ({ params }) => ({ id: Number(params.id), state: "answered" }),
  });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <div id="page">
        <h1 tabIndex={-1}>Inbox</h1>
        <WorkspacePage
          asks={queue}
          hrefOf={() => "#"}
          open={() => undefined}
          project="/p"
          vocab={{}}
        >
          <AnswerButton target={ANN} />
        </WorkspacePage>
      </div>
    </QueryClientProvider>,
  );
}

/** Answers the open ask's one field and sends it. */
async function reply(label: string): Promise<void> {
  await userEvent.type(await screen.findByRole("textbox", { name: label }), "done");
  await userEvent.click(screen.getByRole("button", { name: "Send" }));
}

describe("a workspace page's ask dialog", () => {
  it("moves on to the next waiting ask once a reply is taken, saying how many more wait", async () => {
    stubAnimate();
    renderPage([ANN, BOB]);
    await userEvent.click(screen.getByRole("button", { name: "Answer Ann" }));
    expect(await screen.findByText("1 more ask waits.")).toBeTruthy();
    await reply("Ann's note");
    const bob = await screen.findByRole("textbox", { name: "Bob's note" });
    expect(screen.queryByRole("textbox", { name: "Ann's note" })).toBeNull();
    // Ann's ask is still in this snapshot, but the reply was taken: it no longer counts as waiting.
    expect(bob.closest("form")?.textContent).not.toMatch(/more asks? waits?\./u);
  });

  it("puts focus on the page's heading once the last waiting ask is answered", async () => {
    renderPage([ANN]);
    await userEvent.click(screen.getByRole("button", { name: "Answer Ann" }));
    await reply("Ann's note");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("heading", { name: "Inbox" })),
    );
  });

  it("opens the next waiting ask on its link, before any reply", async () => {
    stubAnimate();
    renderPage([ANN, BOB]);
    await userEvent.click(screen.getByRole("button", { name: "Answer Ann" }));
    await screen.findByText("1 more ask waits.");
    await userEvent.click(screen.getByRole("button", { name: /next/iu }));
    expect(await screen.findByRole("textbox", { name: "Bob's note" })).toBeTruthy();
  });
});
