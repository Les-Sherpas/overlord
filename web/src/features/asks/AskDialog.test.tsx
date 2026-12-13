import { serve } from "@overlord/api/testing/fakeOverlordd";
import { clearDrafts } from "@overlord/core/asks/drafts";
import { type PendingAsk, waitingAfter } from "@overlord/core/asks/reply";
import type { Act } from "@overlord/core/panel/actions";
import { Ctx, type PanelContext } from "@overlord/core/panel/context";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { type ReactNode, StrictMode, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { stubAnimate } from "@/test/animate";
import { stubMatchMedia } from "@/test/matchMedia";
import { AskDialog } from "./AskDialog";

// A fixed clock, four minutes after the asks below were made.
beforeEach(() => {
  vi.useFakeTimers({ now: Date.parse("2026-01-01T00:04:00Z"), toFake: ["Date"] });
});

afterEach(() => {
  clearDrafts();
  vi.useRealTimers();
});

/** overlordd answering every reply with `status` and its `{error}` body. */
function refuse(status: number, error: string) {
  serve({ "POST /api/asks/:id/answer": () => Response.json({ error }, { status }) });
}

/** The panel around the dialog: no words of its own, links that go nowhere. */
function Panel({ children }: { readonly children: ReactNode }) {
  const ctx: PanelContext = {
    act: () => undefined,
    answer: () => undefined,
    hrefOf: () => "/sessions/Cid",
    open: () => undefined,
    project: "/p",
    prompt: () => undefined,
    vocab: {},
  };
  return <Ctx value={ctx}>{children}</Ctx>;
}

/** The dialog for ask `id`, its `act` running each action as the panel does, unless one is given. */
function ask(
  html: string,
  {
    id = 1,
    act = (a: Act) => void a.run().catch(() => undefined),
    call = null,
    onClose = () => undefined,
    onDone,
    settled = false,
    task,
  }: {
    readonly id?: number;
    readonly act?: (a: Act) => void;
    /** The tool call the ask came from: an agent's ask offers Other on its choices. */
    readonly call?: string | null;
    readonly onClose?: () => void;
    readonly onDone?: () => void;
    readonly settled?: boolean;
    /** The title of the task the asking session runs. */
    readonly task?: string;
  } = {},
) {
  return render(
    <Panel>
      <AskDialog
        act={act}
        ask={{ call, created: "2026-01-01T00:00:00Z", html, id, session: "Cid" }}
        onClose={onClose}
        {...(onDone === undefined ? {} : { onDone })}
        {...(task === undefined ? {} : { task })}
        settled={settled}
      />
    </Panel>,
  );
}

/** overlordd taking every reply. */
function take() {
  serve({
    "POST /api/asks/:id/answer": ({ params }) => ({ id: Number(params.id), state: "answered" }),
  });
}

const NOTE = `<form><label>Note <input type="text" name="note"></label></form>`;

describe("AskDialog", () => {
  it("draws every control of a form that repeats a name and a choice's value, under keys of their own", () => {
    const warned = vi.spyOn(console, "error").mockImplementation(() => undefined);
    ask(`<form>
      <label><input type="radio" name="store" value="a"> First</label>
      <label><input type="radio" name="store" value="a"> Second</label>
      <label>Note <input type="text" name="note" required></label>
      <label>Note again <input type="text" name="note" required></label>
    </form>`);
    expect(screen.getAllByRole("radio")).toHaveLength(2);
    expect(screen.getAllByRole("textbox")).toHaveLength(2);
    expect(warned.mock.calls.flat().join(" ")).not.toMatch(/same key/u);
  });

  it("refuses to answer while a required control is empty, focusing it, and answers once it is filled", async () => {
    const user = userEvent.setup();
    const act = vi.fn();
    ask(`<form><label>Note <input type="text" name="note" required></label></form>`, {
      act,
      id: 2,
    });
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(act).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toBeDefined();
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: /note/iu }));
    await user.type(screen.getByRole("textbox", { name: /note/iu }), "a note");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(act).toHaveBeenCalledTimes(1);
    expect(act.mock.calls[0]?.[0]).toMatchObject({ label: "Answered Cid's ask" });
  });

  it("keeps the session's heading as its title and its paragraphs as context, and says who asked when", async () => {
    ask(`<form><h3>Release 0.14 is ready</h3><p>The rollback path is flagged.</p>
      <label>Go? <input type="text" name="go"></label></form>`);
    expect(screen.getByRole("heading", { name: "Release 0.14 is ready" })).toBeDefined();
    expect(screen.getByText("The rollback path is flagged.")).toBeDefined();
    expect(screen.getByRole("link", { name: "Cid" }).getAttribute("href")).toBe("/sessions/Cid");
    expect(screen.getByText(/Asked 4m ago by session/u)).toBeDefined();
    // The session's link sits above the form; focus still opens on the first answer.
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("textbox", { name: /go/iu })),
    );
  });

  it("names the task the asking session runs beside it, in the heading and in who asked", () => {
    ask(NOTE, { task: "Fix the login redirect" });
    expect(screen.getByRole("heading").textContent).toBe("Answer Cid (Fix the login redirect)");
    cleanup();
    ask(`<form><h3>Ship it?</h3><label>Go? <input type="text" name="go"></label></form>`, {
      task: "Fix the login redirect",
    });
    expect(screen.getByText(/Asked 4m ago by session/u).textContent).toMatch(
      /^Asked 4m ago by session Cid \(Fix the login redirect\)\./u,
    );
  });

  it("draws a select as one, its empty-valued placeholder a prompt, never a preselected answer", async () => {
    const user = userEvent.setup();
    const act = vi.fn();
    // Like the report's `main` select: an empty-valued placeholder, no option marked `selected`.
    ask(
      `<form><label>Rollout region <select name="region" required><option value="">Choose…</option>
        <option value="eu">Europe</option><option value="us">America</option></select></label></form>`,
      { act, id: 3 },
    );
    const region = screen.getByRole("combobox", { name: /rollout region/iu });
    expect(region).toHaveProperty("value", "");
    const offered = Array.from(
      region.querySelectorAll("option:not([hidden])"),
      (o) => o.textContent,
    );
    expect(offered).toEqual(["Europe", "America"]);
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(act).not.toHaveBeenCalled();
    await user.selectOptions(region, "Europe");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(act).toHaveBeenCalledTimes(1);
  });

  it("asks before it declines the ask", async () => {
    const user = userEvent.setup();
    const act = vi.fn();
    ask(`<form><label>Note <input type="text" name="note"></label></form>`, { act, id: 4 });
    await user.click(screen.getByRole("button", { name: "Decline to answer…" }));
    expect(act).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Keep the ask" }));
    await user.click(screen.getByRole("button", { name: "Decline to answer…" }));
    await user.click(screen.getByRole("button", { name: "Decline" }));
    expect(act.mock.calls[0]?.[0]).toMatchObject({ label: "Declined Cid's ask" });
  });

  it("stays open with the answers in place when overlordd refuses the reply, in the owner's words, and keeps the draft on reopening", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const act = vi.fn((a: Act) => void a.run().catch(() => undefined));
    refuse(409, "ask 5 is answered");
    const html = `<form><label>Note <input type="text" name="note"></label></form>`;
    ask(html, { act, id: 5, onClose });
    await user.type(screen.getByRole("textbox", { name: /note/iu }), "kept");
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(
      await screen.findByText("Cid's ask was already answered, so this reply was not sent."),
    ).toBeDefined();
    expect(screen.getByText("Not sent; your answers are still here.")).toBeDefined();
    // The dialog shows the refusal; the panel's toast stays quiet about it and never claims an answer while pending.
    expect(act.mock.calls[0]?.[0]).toMatchObject({
      inline: true,
      pending: "Sending your answer to Cid…",
    });
    // Send stayed focusable through the round trip, so focus never fell to the page.
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Send" }));
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole("textbox", { name: /note/iu })).toHaveProperty("value", "kept");
    cleanup();
    ask(html, { id: 5 });
    expect(screen.getByRole("textbox", { name: /note/iu })).toHaveProperty("value", "kept");
  });

  it("never says a reply was not sent when no answer came back", async () => {
    const user = userEvent.setup();
    serve({
      "POST /api/asks/:id/answer": () => {
        throw new TypeError("Failed to fetch");
      },
    });
    ask(`<form><label>Note <input type="text" name="note"></label></form>`, { id: 7 });
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("No word back; your answers are still here.")).toBeDefined();
    expect(screen.queryByText(/Not sent/u)).toBeNull();
    expect(screen.queryByText(/Failed to fetch/u)).toBeNull();
  });

  it("never says a reply was not sent once overlordd took it and failed to hand it on", async () => {
    const user = userEvent.setup();
    refuse(409, "rpc Cid is not running");
    ask(`<form><label>Note <input type="text" name="note"></label></form>`, { id: 9 });
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Not delivered.")).toBeDefined();
    expect(screen.queryByText(/Not sent/u)).toBeNull();
  });

  it("keeps the ask waiting when the sign-in was refused, and says to sign in again", async () => {
    const user = userEvent.setup();
    refuse(401, "sign in first");
    ask(`<form><label>Note <input type="text" name="note"></label></form>`, { id: 10 });
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Not sent; your answers are still here.")).toBeDefined();
    expect(screen.getByText(/Sign in again/u)).toBeDefined();
    expect(screen.queryByText(/closed/u)).toBeNull();
  });

  it("steps through every waiting ask in turn, wrapping to the oldest", () => {
    const asks = [1, 2, 3].map((id) => ({ html: "", id, session: "Cid" }));
    const ids = (id: number) => waitingAfter(asks, id).map((a) => a.id);
    expect(ids(1)).toEqual([2, 3]);
    expect(ids(2)).toEqual([3, 1]);
    expect(ids(3)).toEqual([1, 2]);
    // The open ask settled elsewhere: every listed ask follows it.
    expect(ids(4)).toEqual([1, 2, 3]);
  });

  it("says a select the form preset was not picked, and counts only what the owner answered", async () => {
    const user = userEvent.setup();
    ask(
      `<form><label>Repo <select name="repo" required><option value="a">Alpha</option>
        <option value="b">Beta</option></select></label>
        <label>Note <input type="text" name="note"></label></form>`,
      { id: 8 },
    );
    const repo = screen.getByRole("combobox", { name: /repo/iu });
    expect(screen.getByText("Preset by Cid's form; check it.")).toBeDefined();
    expect(repo.getAttribute("aria-describedby")).toMatch(/hint/u);
    expect(screen.getByText("0 of 2 answered")).toBeDefined();
    await user.selectOptions(repo, "Beta");
    expect(screen.queryByText(/Preset by/u)).toBeNull();
    expect(screen.getByText("1 of 2 answered")).toBeDefined();
  });

  it("says when the ask was settled elsewhere, leaves only Close and gives it focus", async () => {
    ask(`<form><label>Note <input type="text" name="note"></label></form>`, {
      id: 6,
      settled: true,
    });
    expect(screen.getByText(/settled elsewhere/u)).toBeDefined();
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    expect(screen.queryByText(/Closing keeps the ask waiting/u)).toBeNull();
    // The dialog's own × is a Close too, after the form; the footer's comes first.
    const [footer, ...rest] = screen.getAllByRole("button", { name: "Close" });
    expect(rest).toHaveLength(1);
    await waitFor(() => expect(document.activeElement).toBe(footer));
  });

  it("closes through onDone and forgets the draft once overlordd takes the answer", async () => {
    const user = userEvent.setup();
    take();
    const onClose = vi.fn();
    const onDone = vi.fn();
    ask(NOTE, { id: 11, onClose, onDone });
    await user.type(screen.getByRole("textbox", { name: /note/iu }), "sent");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(onDone).toHaveBeenCalledOnce());
    expect(onClose).not.toHaveBeenCalled();
    cleanup();
    ask(NOTE, { id: 11 });
    expect(screen.getByRole("textbox", { name: /note/iu })).toHaveProperty("value", "");
  });

  it("closes through onClose once overlordd takes the answer when no onDone is given", async () => {
    const user = userEvent.setup();
    take();
    const onClose = vi.fn();
    ask(NOTE, { id: 12, onClose });
    await user.type(screen.getByRole("textbox", { name: /note/iu }), "sent");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  });

  it("drops the draft of an ask settled elsewhere once its dialog is closed", async () => {
    const user = userEvent.setup();
    ask(NOTE, { id: 13 });
    await user.type(screen.getByRole("textbox", { name: /note/iu }), "half");
    cleanup();
    ask(NOTE, { id: 13, settled: true });
    const [close] = screen.getAllByRole("button", { name: "Close" });
    await user.click(close as HTMLElement);
    cleanup();
    ask(NOTE, { id: 13 });
    expect(screen.getByRole("textbox", { name: /note/iu })).toHaveProperty("value", "");
  });
});

describe("a booldeck card", () => {
  const DECK = `<form><booldeck><card name="pr-1"><p>Merge #1?</p></card></booldeck>
    <label>Note <input type="text" name="note"></label></form>`;
  const pressed = (name: string) =>
    screen.getByRole("button", { name }).getAttribute("aria-pressed");

  it("answers Yes on a press, and skips the card on a second press", async () => {
    const user = userEvent.setup();
    ask(DECK, { id: 20 });
    await user.click(screen.getByRole("button", { name: "Yes" }));
    expect(pressed("Yes")).toBe("true");
    expect(pressed("No")).toBe("false");
    await user.click(screen.getByRole("button", { name: "Yes" }));
    expect(pressed("Yes")).toBe("false");
  });

  it("answers No with ← and Yes with → on the card, but not from a field's arrows", () => {
    ask(DECK, { id: 21 });
    const yes = screen.getByRole("button", { name: "Yes" });
    fireEvent.keyDown(yes, { key: "ArrowLeft" });
    expect(pressed("No")).toBe("true");
    fireEvent.keyDown(yes, { key: "ArrowRight" });
    expect(pressed("Yes")).toBe("true");
    fireEvent.click(yes);
    const field = document.createElement("input");
    screen.getByRole("group", { name: "Merge #1?" }).append(field);
    fireEvent.keyDown(field, { key: "ArrowRight" });
    expect(pressed("Yes")).toBe("false");
    field.remove();
  });
});

describe("a group's Other", () => {
  const STORE = `<form><p>Session store</p>
    <label><input type="radio" name="store" value="sqlite" checked> SQLite</label>
    <label><input type="radio" name="store" value="redis"> Redis</label></form>`;

  it("checks Other as words are typed, unchecking the listed choice, and a listed pick unchecks Other", async () => {
    const user = userEvent.setup();
    ask(STORE, { call: "call-1", id: 30 });
    const sqlite = screen.getByRole<HTMLInputElement>("radio", { name: "SQLite" });
    const other = screen.getByRole<HTMLInputElement>("radio", { name: "Other" });
    expect(sqlite.checked).toBe(true);
    await user.type(screen.getByRole("textbox", { name: /other answer/u }), "Postgres");
    expect(other.checked).toBe(true);
    expect(sqlite.checked).toBe(false);
    await user.click(screen.getByRole("radio", { name: "Redis" }));
    expect(other.checked).toBe(false);
    expect(screen.getByRole<HTMLInputElement>("radio", { name: "Redis" }).checked).toBe(true);
  });

  it("is a radio in a label of its own, so the room round the box checks it under a finger", async () => {
    const user = userEvent.setup();
    ask(STORE, { call: "call-1", id: 31 });
    const other = screen.getByRole<HTMLInputElement>("radio", { name: "Other" });
    const label = other.closest("label");
    // Its own label: the one the listed options wrap is a different element, and the text field is not inside it.
    expect(label?.querySelector("input[type=text], input:not([type])")).toBeNull();
    await user.click(label as HTMLElement);
    expect(other.checked).toBe(true);
    expect(screen.getByRole<HTMLInputElement>("radio", { name: "SQLite" }).checked).toBe(false);
  });
});

/** Ask `id`, titled "Ask <id>", its one field labelled `label`. */
const asked = (id: number, label: string): PendingAsk => ({
  call: null,
  created: "2026-01-01T00:00:00Z",
  html: `<form><h3>Ask ${id}</h3><label>${label} <input type="text" name="note"></label></form>`,
  id,
  session: "Cid",
});
const STEPS = [asked(40, "First"), asked(41, "Second"), asked(42, "Third")];

/** The dialog over `STEPS` as a page holds it: a reply taken, or the next link, opens the next ask. */
function Steps({ onClose }: { readonly onClose: (id: number) => void }) {
  const [at, setAt] = useState(0);
  const current = STEPS[at];
  if (current === undefined) {
    return null;
  }
  const next = () => setAt(at + 1);
  return (
    <Panel>
      <AskDialog
        act={(a) => void a.run().catch(() => undefined)}
        ask={current}
        more={STEPS.length - at - 1}
        onClose={() => onClose(current.id)}
        onDone={next}
        onNext={next}
        settled={false}
      />
    </Panel>
  );
}

describe("the dialog stepping through asks", () => {
  /** Opens the first ask, answers it, and waits for the second. */
  async function answerFirst(onClose: (id: number) => void = () => undefined) {
    take();
    const user = userEvent.setup();
    render(<Steps onClose={onClose} />);
    const dialog = await screen.findByRole("dialog");
    await user.type(screen.getByRole("textbox", { name: "First" }), "done");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("textbox", { name: "Second" });
    return { dialog, user };
  }

  it("stays open and steps to the next ask: the old one leaves inert, focus and the screen reader go to the new one", async () => {
    const { calls, finish } = stubAnimate();
    const { dialog } = await answerFirst();
    expect(screen.getByRole("dialog")).toBe(dialog);
    expect(screen.queryByRole("textbox", { name: "First" })).toBeNull();
    const old = dialog.querySelector<HTMLFormElement>("form[inert]");
    expect(old?.getAttribute("aria-hidden")).toBe("true");
    // The answered ask leaves as it was answered.
    expect(old?.querySelector("input")?.value).toBe("done");
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Second" }));
    expect(dialog.querySelector("[aria-live=polite]")?.textContent).toMatch(/^Ask 41\. Asked/u);
    const next = screen.getByRole("textbox", { name: "Second" }).closest("form");
    const leave = calls.find((c) => c.el === old);
    const arrive = calls.find((c) => c.el === next);
    expect(leave?.keyframes.at(-1)).toEqual({ opacity: 0, transform: "translateX(-12px)" });
    expect(leave?.options.duration).toBe(100);
    expect(arrive?.keyframes[0]).toEqual({ opacity: 0, transform: "translateX(12px)" });
    expect(arrive?.options).toMatchObject({ delay: 60, duration: 240 });
    finish();
    expect(old?.isConnected).toBe(false);
  });

  it("moves nothing when it opens, only when it steps", async () => {
    const { calls } = stubAnimate();
    render(<Steps onClose={() => undefined} />);
    await screen.findByRole("textbox", { name: "First" });
    expect(calls).toHaveLength(0);
  });

  it("only fades between asks for a reader who asked for less motion", async () => {
    stubMatchMedia(true);
    const { calls } = stubAnimate();
    await answerFirst();
    expect(calls.length).toBeGreaterThan(0);
    for (const { keyframes } of calls) {
      expect(keyframes.every((frame) => Object.keys(frame).join() === "opacity")).toBe(true);
    }
  });

  it("closes on Escape from the ask it stepped to, leaving that ask waiting", async () => {
    stubAnimate();
    const onClose = vi.fn();
    const { user } = await answerFirst(onClose);
    await user.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalledWith(41);
  });

  it("moves nothing on open and leaves one ghost per step under StrictMode", async () => {
    const { calls } = stubAnimate();
    take();
    const user = userEvent.setup();
    render(
      <StrictMode>
        <Steps onClose={() => undefined} />
      </StrictMode>,
    );
    await user.type(await screen.findByRole("textbox", { name: "First" }), "done");
    expect(calls).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByRole("textbox", { name: "Second" });
    expect(screen.getByRole("dialog").querySelectorAll("form[inert]")).toHaveLength(1);
  });

  it("measures the box at rest and drops the last height move when it steps again inside it", async () => {
    const { calls } = stubAnimate();
    let read = 0;
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(() => (read += 100));
    const user = userEvent.setup();
    render(<Steps onClose={() => undefined} />);
    await user.click(await screen.findByRole("button", { name: "Open the next one" }));
    await screen.findByRole("textbox", { name: "Second" });
    await user.click(screen.getByRole("button", { name: "Open the next one" }));
    await screen.findByRole("textbox", { name: "Third" });
    const heights = calls.filter((c) => c.keyframes.some((frame) => "height" in frame));
    expect(heights).toHaveLength(2);
    expect(heights[0]?.run.cancelled).toBe(true);
    expect(heights[1]?.run.cancelled).toBe(false);
  });
});
