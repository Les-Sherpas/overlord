import { serve } from "@overlord/api/testing/fakeOverlordd";
import { clearDrafts } from "@overlord/core/asks/drafts";
import type { PendingAsk } from "@overlord/core/asks/reply";
import type { Act } from "@overlord/core/panel/actions";
import { Ctx, type PanelContext } from "@overlord/core/panel/context";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AskForm } from "./AskForm";

afterEach(() => {
  cleanup();
  clearDrafts();
});

const NOTE = `<form><label>Note <input type="text" name="note"></label></form>`;
const run = (a: Act) => void a.run().catch(() => undefined);

function draw(
  html: string,
  {
    id = 1,
    call = null,
    act = run,
  }: { id?: number; call?: string | null; act?: (a: Act) => void } = {},
) {
  const ctx: PanelContext = {
    act,
    hrefOf: () => "#",
    open: () => undefined,
    openAsk: () => undefined,
    project: "/p",
    prompt: () => undefined,
    vocab: {},
  };
  const ask: PendingAsk = { call, created: "2026-01-01T00:00:00Z", html, id, session: "Cid" };
  return render(
    <Ctx value={ctx}>
      <AskForm ask={ask} />
    </Ctx>,
  );
}

function take() {
  serve({
    "POST /api/asks/:id/answer": ({ params }) => ({ id: Number(params.id), state: "answered" }),
  });
}

describe("AskForm", () => {
  it("draws every control of a form that repeats a name and a choice's value", () => {
    draw(`<form>
      <label><input type="radio" name="store" value="a"> First</label>
      <label><input type="radio" name="store" value="a"> Second</label>
      <label>Note <input type="text" name="note" required></label>
      <label>Note again <input type="text" name="note" required></label></form>`);
    expect(screen.getAllByRole("radio")).toHaveLength(2);
    expect(screen.getAllByRole("textbox")).toHaveLength(2);
  });

  it("refuses to send while a required control is empty, focusing it, and sends once it is filled", async () => {
    const act = vi.fn();
    draw(`<form><label>Note <input type="text" name="note" required></label></form>`, {
      act,
      id: 2,
    });
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(act).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toBeDefined();
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: /note/iu }));
    await userEvent.type(screen.getByRole("textbox", { name: /note/iu }), "a note");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(act.mock.calls[0]?.[0]).toMatchObject({ label: "Answered Cid's ask" });
  });

  it("sends the answer to the ask's session and says so once overlordd took it", async () => {
    take();
    draw(NOTE, { id: 3 });
    await userEvent.type(screen.getByRole("textbox", { name: /note/iu }), "sent");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Sent to Cid.")).toBeDefined();
  });

  it("locks the exact submitted values until a refusal lets the owner edit again", async () => {
    const user = userEvent.setup();
    let finish: (reply: Response) => void = () => undefined;
    const response = new Promise<Response>((resolve) => {
      finish = resolve;
    });
    const calls = serve({ "POST /api/asks/:id/answer": () => response });
    draw(NOTE, { id: 7 });
    const note = screen.getByRole("textbox", { name: /note/iu });
    await user.type(note, "original");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(screen.getByRole("button", { name: "Sending…" })).toBeTruthy();
    expect(note).toHaveProperty("disabled", true);
    await user.type(note, " extra");
    expect(note).toHaveProperty("value", "original");
    expect(calls.find((call) => call.method === "POST")?.body).toMatchObject({
      data: { note: "original" },
    });
    finish(Response.json({ error: "invalid note" }, { status: 400 }));
    expect(await screen.findByText("Not sent; your answers are still here.")).toBeDefined();
    await user.type(note, " revised");
    expect(note).toHaveProperty("value", "original revised");
  });

  it("answers one booldeck card on an arrow press, not on its auto-repeat", () => {
    draw("<form><booldeck><card name='first'><p>First decision</p></card></booldeck></form>");
    const yes = screen.getByRole("button", { name: "Yes" });
    yes.focus();
    fireEvent.keyDown(yes, { key: "ArrowRight" });
    expect(yes.getAttribute("aria-pressed")).toBe("true");
    expect(fireEvent.keyDown(yes, { key: "ArrowRight", repeat: true })).toBe(false);
    expect(yes.getAttribute("aria-pressed")).toBe("true");
    fireEvent.keyUp(yes, { key: "ArrowRight" });
    fireEvent.keyDown(yes, { key: "ArrowRight" });
    expect(yes.getAttribute("aria-pressed")).toBe("false");
  });

  it("asks before it declines the ask, then declines", async () => {
    const act = vi.fn();
    draw(NOTE, { act, id: 4 });
    await userEvent.click(screen.getByRole("button", { name: "Decline to answer…" }));
    expect(act).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Keep the ask" }));
    await userEvent.click(screen.getByRole("button", { name: "Decline to answer…" }));
    await userEvent.click(screen.getByRole("button", { name: "Decline" }));
    expect(act.mock.calls[0]?.[0]).toMatchObject({ label: "Declined Cid's ask" });
  });

  it("keeps the answers and the draft when overlordd refuses the reply, in the owner's words", async () => {
    serve({
      "POST /api/asks/:id/answer": () =>
        Response.json({ error: "ask 5 is answered" }, { status: 409 }),
    });
    draw(NOTE, { id: 5 });
    await userEvent.type(screen.getByRole("textbox", { name: /note/iu }), "kept");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Not sent; your answers are still here.")).toBeDefined();
    expect(screen.getByRole("textbox", { name: /note/iu })).toHaveProperty("value", "kept");
    cleanup();
    draw(NOTE, { id: 5 });
    expect(screen.getByRole("textbox", { name: /note/iu })).toHaveProperty("value", "kept");
  });

  it("counts only what the owner answered, and says a preset select was not picked", async () => {
    draw(
      `<form><label>Repo <select name="repo" required><option value="a">Alpha</option><option value="b">Beta</option></select></label>
        <label>Note <input type="text" name="note"></label></form>`,
      { id: 8 },
    );
    expect(screen.getByText("Preset by Cid's form; check it.")).toBeDefined();
    expect(screen.getByText("0 of 2 answered")).toBeDefined();
    await userEvent.selectOptions(screen.getByRole("combobox", { name: /repo/iu }), "Beta");
    await waitFor(() => expect(screen.getByText("1 of 2 answered")).toBeDefined());
  });
});
