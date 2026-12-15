import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import type { PendingAsk } from "@overlord/core/asks/reply";
import type { ActionCard as Card } from "@overlord/core/chat/action-card";
import type { Act } from "@overlord/core/panel/actions";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ActionCard } from "./ActionCard";

const CARD: Card = {
  actions: [
    { danger: false, default: true, id: "install", label: "Install" },
    { danger: false, default: false, id: "revise", label: "Revise" },
    { danger: true, default: false, id: "drop", label: "Drop it" },
  ],
  body: "<p>Tasks panel</p><button>Fake install</button><script>fetch('/x')</script>",
  id: "tasks-panel",
  title: "Tasks panel v2",
};

const PENDING: PendingAsk = {
  call: "toolu_1",
  card: CARD,
  created: null,
  html: "<form></form>",
  id: 7,
  session: "Lead",
};

let calls: Call[] = [];

beforeEach(() => {
  calls = serve({
    "POST /api/asks/:id/answer": ({ body, params }) => ({
      id: Number(params.id),
      state:
        typeof body === "object" && body !== null && "cancelled" in body ? "cancelled" : "answered",
    }),
  });
});

const act = vi.fn((a: Act) => void a.run());

function draw(props: Partial<Parameters<typeof ActionCard>[0]> = {}) {
  act.mockClear();
  return render(
    <ActionCard
      act={act}
      answer={undefined}
      card={CARD}
      followed={false}
      pending={PENDING}
      revised={false}
      {...props}
    />,
  );
}

const answers = () => calls.filter((c) => c.path.endsWith("/answer"));

describe("an action card in the chat", () => {
  it("draws the body in a frame that may only run scripts, and the buttons outside it", () => {
    draw();
    const frame = screen.getByTitle("Tasks panel v2");
    expect(frame.tagName).toBe("IFRAME");
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(frame.getAttribute("srcdoc")).toMatch(
      /^<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:">/u,
    );
    // The body's own button is inside the frame, out of the page: only the host's buttons are in the document.
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual([
      "Install",
      "Revise",
      "Drop it",
      "Dismiss",
    ]);
    expect(screen.queryByText("Fake install")).toBeNull();
  });

  it("a click sends the action with the label as the words, and the note when one was written", async () => {
    const user = userEvent.setup();
    draw();
    await user.type(screen.getByLabelText("Note (optional)"), "  after the demo ");
    await user.click(screen.getByRole("button", { name: "Revise" }));
    await waitFor(() => expect(answers()).toHaveLength(1));
    expect(answers()[0]?.path).toBe("/api/asks/7/answer");
    expect(answers()[0]?.body).toEqual({
      data: { action: "revise", note: "after the demo" },
      lines: "Revise",
    });
    expect(await screen.findByText("Sent")).toBeTruthy();
  });

  it("a click without a note sends the action alone", async () => {
    const user = userEvent.setup();
    draw();
    await user.click(screen.getByRole("button", { name: "Install" }));
    await waitFor(() => expect(answers()).toHaveLength(1));
    expect(answers()[0]?.body).toEqual({ data: { action: "install" }, lines: "Install" });
  });

  it("Dismiss sends a cancellation", async () => {
    const user = userEvent.setup();
    draw();
    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(answers()).toHaveLength(1));
    expect(answers()[0]?.body).toEqual({ cancelled: true });
  });

  it("a settled card shows the choice and no buttons, a revised one says so", () => {
    const { unmount } = draw({
      answer: { kind: "answered", lines: ['Chose "Revise"', "Note: later"] },
      pending: undefined,
    });
    expect(screen.getByText('Chose "Revise"')).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
    unmount();
    draw({ pending: undefined, revised: true });
    expect(screen.getByText("Replaced by a newer version")).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("a card without actions is only shown", () => {
    draw({ card: { actions: [], id: "r", title: "Report" }, pending: undefined });
    expect(screen.getByText("Report")).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.queryByTitle("Report")).toBeNull();
  });
});
