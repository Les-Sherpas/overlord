import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import type { PendingAsk } from "@overlord/core/asks/reply";
import type { Act } from "@overlord/core/panel/actions";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { AskCard } from "./AskCard";

const NAMED =
  '<form><h3>Who runs the rollout?</h3><label>Name <input type="text" name="who" required></label><label>Note <textarea name="note"></textarea></label></form>';
const WHERE =
  '<form><h3>Where to?</h3><fieldset><legend>Place</legend><label><input type="radio" name="place" value="a"> First</label><label><input type="radio" name="place" value="b"> Second</label></fieldset></form>';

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

/** Each test's own ask id: the drafts are kept by id for as long as the page lives. */
let nextId = 100;
function pendingAsk(html: string): PendingAsk {
  nextId += 1;
  return { call: `toolu_${nextId}`, created: null, html, id: nextId, session: "Lead" };
}

/** An action runs as the panel would run it. */
const act = vi.fn((a: Act) => void a.run());

function draw(
  html: string,
  state: {
    pending?: PendingAsk | undefined;
    answer?: Parameters<typeof AskCard>[0]["answer"];
  } = {},
) {
  act.mockClear();
  render(
    <AskCard
      act={act}
      answer={state.answer}
      followed={false}
      superseded={false}
      html={html}
      pending={"pending" in state ? state.pending : pendingAsk(html)}
      project="/test/workspace"
      session="Lead"
    />,
  );
}

const answers = () => calls.filter((c) => c.path.endsWith("/answer"));

describe("an ask in the chat", () => {
  it("refuses to send with a required answer empty, says so and focuses that control", async () => {
    draw(NAMED);
    await userEvent.click(screen.getByRole("button", { name: /^Send/u }));
    expect(await screen.findByText("Required.")).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Name" }));
    expect(act).not.toHaveBeenCalled();
  });

  it("focuses the checked radio of a group that needs saying more, not the group's first", async () => {
    draw(WHERE);
    await userEvent.click(screen.getByRole("radio", { name: "Other" }));
    await userEvent.click(screen.getByRole("button", { name: /^Send/u }));
    expect(await screen.findByText("Say what, or pick one of the options.")).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole("radio", { name: "Other" }));
    expect(act).not.toHaveBeenCalled();
  });

  it("sends the answers on Send once every one passes", async () => {
    draw(NAMED);
    await userEvent.type(screen.getByRole("textbox", { name: "Name" }), "Ann");
    await userEvent.click(screen.getByRole("button", { name: /^Send/u }));
    expect(act).toHaveBeenCalledOnce();
    expect(act.mock.calls[0]?.[0].label).toBe("Answered Lead's ask");
    await waitFor(() => expect(answers()).toHaveLength(1));
    expect(answers()[0]?.body).toMatchObject({ data: { who: "Ann" } });
  });

  it("sends a valid form on Ctrl+Enter", async () => {
    draw(NAMED);
    await userEvent.type(
      screen.getByRole("textbox", { name: "Name" }),
      "Ann{Control>}{Enter}{/Control}",
    );
    await waitFor(() => expect(answers()).toHaveLength(1));
    expect(answers()[0]?.body).toMatchObject({ data: { who: "Ann" } });
  });

  it("declines the ask on Dismiss, whatever the form holds", async () => {
    draw(NAMED);
    await userEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(act.mock.calls[0]?.[0].label).toBe("Declined Lead's ask");
    await waitFor(() => expect(answers()).toHaveLength(1));
    expect(answers()[0]?.body).toEqual({ cancelled: true });
  });

  it("shows the answers a settled ask got", () => {
    draw(NAMED, { answer: { kind: "answered", lines: ["Name: Ann"] }, pending: undefined });
    expect(screen.getByRole("region", { name: "Ask: Who runs the rollout?" })).toBeTruthy();
    expect(screen.getByText("Answered")).toBeTruthy();
    expect(screen.getByText("Name: Ann")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Dismiss" })).toBeNull();
  });

  it("says a dismissed ask got no answer", () => {
    draw(NAMED, { answer: { kind: "dismissed" }, pending: undefined });
    expect(screen.getByText("Dismissed")).toBeTruthy();
    expect(screen.getByText("Dismissed without an answer.")).toBeTruthy();
  });

  it("draws an ask overlordd does not keep yet as opening, read-only", () => {
    draw(NAMED, { pending: undefined });
    expect(screen.getByText("Opening…")).toBeTruthy();
    expect(screen.getByRole("textbox", { name: "Name" })).toHaveProperty("disabled", true);
    expect(screen.queryByRole("button", { name: /^Send/u })).toBeNull();
  });

  it("draws an ask no longer kept as no longer open", () => {
    act.mockClear();
    render(
      <AskCard
        act={act}
        answer={undefined}
        followed={true}
        superseded={false}
        html={NAMED}
        pending={undefined}
        project="/test/workspace"
        session="Lead"
      />,
    );
    expect(screen.getByText("No longer open")).toBeTruthy();
    expect(screen.getByRole("textbox", { name: "Name" })).toHaveProperty("disabled", true);
  });

  it("draws an ask a later one superseded as superseded, with no Send or Dismiss", () => {
    act.mockClear();
    render(
      <AskCard
        act={act}
        answer={undefined}
        followed={true}
        superseded={true}
        html={NAMED}
        pending={undefined}
        project="/test/workspace"
        session="Lead"
      />,
    );
    expect(screen.getByText("Superseded")).toBeTruthy();
    expect(screen.queryByText("No longer open")).toBeNull();
    expect(screen.getByRole("textbox", { name: "Name" })).toHaveProperty("disabled", true);
    expect(screen.queryByRole("button", { name: /^Send/u })).toBeNull();
    expect(screen.queryByRole("button", { name: "Dismiss" })).toBeNull();
  });
});
