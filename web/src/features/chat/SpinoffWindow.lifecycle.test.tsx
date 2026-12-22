import { type Handler, serve } from "@overlord/api/testing/fakeOverlordd";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRef, useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { FakeEventSource } from "@/test/fakeEventSource";
import { SpinoffWindow } from "./SpinoffWindow";

const project = "/test/workspace";
const firstQuote = { excerpt: "First excerpt", source: { at: null, author: "Ann", key: "a:1" } };
const nextQuote = { excerpt: "Next excerpt", source: { at: null, author: "Ann", key: "a:2" } };

function WindowHost() {
  const frame = useRef<HTMLDivElement>(null);
  const [quote, select] = useState<typeof firstQuote | null>(firstQuote);
  return (
    <div ref={frame}>
      <button onClick={() => select(nextQuote)} type="button">
        Spin off from the next excerpt
      </button>
      {quote === null ? null : (
        <SpinoffWindow
          frame={frame}
          key={quote.excerpt}
          onClose={() => select(null)}
          project={project}
          quote={quote}
          session="Ann"
        />
      )}
    </div>
  );
}

function serveFork(prompt: Handler, close: Handler = () => ({ closed: true })) {
  let forks = 0;
  return serve({
    "DELETE /api/spinoffs/:id": close,
    "POST /api/sessions/:id/spinoff": () => ({ id: `fork-${++forks}` }),
    "POST /api/spinoffs/:id/prompt": prompt,
  });
}

async function openFork(path: string) {
  const stream = await waitFor(() => {
    const found = FakeEventSource.all.find((candidate) => candidate.url === path);
    if (found === undefined) {
      throw new Error(`No event stream opened for ${path}`);
    }
    return found;
  });
  act(() => stream.open());
  return stream;
}

function defer<T>() {
  let settle: (value: T) => void = () => {
    throw new Error("The request has no response resolver");
  };
  const response = new Promise<T>((resolve) => {
    settle = resolve;
  });
  return { response, settle };
}

function refused() {
  return Response.json({ error: "The fork did not admit the prompt" }, { status: 409 });
}

const draft = () =>
  screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message to the spin-off" });

it("holds the spin-off's top and right edges when keyboard resize reaches both frame limits", () => {
  serveFork(() => ({ prompted: true }));
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 900, 600),
  );
  render(<WindowHost />);
  fireEvent.click(screen.getByRole("button", { name: "Spin off from the next excerpt" }));
  const window = screen.getByRole("region", { name: "Spin-off" });
  const resize = screen.getByRole("button", { name: "Resize the spin-off (arrow keys)" });
  const edge = () => Number.parseFloat(window.style.left) + Number.parseFloat(window.style.width);
  const right = edge();
  const top = window.style.top;

  for (let i = 0; i < 10; i += 1) {
    fireEvent.keyDown(resize, { key: "ArrowRight" });
  }
  expect(window.style.width).toBe("260px");
  expect(edge()).toBe(right);

  for (let i = 0; i < 60; i += 1) {
    fireEvent.keyDown(resize, { key: "ArrowLeft" });
    fireEvent.keyDown(resize, { key: "ArrowDown" });
  }
  expect(window.style.left).toBe("0px");
  expect(edge()).toBe(right);
  expect(window.style.top).toBe(top);
  expect(Number.parseFloat(window.style.top) + Number.parseFloat(window.style.height)).toBe(600);
});

describe("spin-off lifecycle", () => {
  it("restores the original draft and quote on refusal, then lets the user send them", async () => {
    let prompts = 0;
    const calls = serveFork(() => (++prompts === 1 ? refused() : { prompted: true }));
    render(<WindowHost />);
    await openFork("/api/spinoffs/fork-1/events");
    const user = userEvent.setup();
    await user.type(draft(), "  What changed?  {Enter}");

    await screen.findByText("The fork did not admit the prompt");
    const retry = screen.getByRole("button", { name: "Send" });
    expect(draft().value).toBe("  What changed?  ");
    expect(screen.getByText(firstQuote.excerpt)).toBeTruthy();
    await user.click(retry);
    await waitFor(() => expect(prompts).toBe(2));
    const sent = calls.filter((call) => call.path.endsWith("/prompt")).map((call) => call.body);
    expect(sent[1]).toEqual(sent[0]);
    expect(sent[1]).toMatchObject({ message: expect.stringContaining(firstQuote.excerpt) });
  });

  it("does not replace a newer draft or attach the failed prompt's quote", async () => {
    const prompt = defer<Response>();
    const calls = serveFork(() => prompt.response);
    render(<WindowHost />);
    await openFork("/api/spinoffs/fork-1/events");
    const user = userEvent.setup();
    await user.type(draft(), "Old draft{Enter}");
    await waitFor(() => expect(calls.some((call) => call.path.endsWith("/prompt"))).toBe(true));
    fireEvent.change(draft(), { target: { value: "New draft" } });
    await act(async () => prompt.settle(refused()));

    await screen.findByText("The fork did not admit the prompt");
    expect(draft().value).toBe("New draft");
    expect(screen.queryByText(firstQuote.excerpt)).toBeNull();
  });

  it("does not revive a finished turn when its admission answers late", async () => {
    const prompt = defer<{ readonly prompted: true }>();
    const calls = serveFork(() => prompt.response);
    render(<WindowHost />);
    const stream = await openFork("/api/spinoffs/fork-1/events");
    const user = userEvent.setup();
    await user.type(draft(), "First draft{Enter}");
    await waitFor(() => expect(calls.some((call) => call.path.endsWith("/prompt"))).toBe(true));
    act(() => {
      stream.emit("agent", JSON.stringify({ type: "agent_start" }), "1.1");
      stream.emit("agent", JSON.stringify({ type: "agent_end" }), "1.2");
    });
    await user.type(draft(), "Next draft");
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Send" }).disabled).toBe(true);

    await act(async () => prompt.settle({ prompted: true }));
    expect(draft().value).toBe("Next draft");
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Send" }).disabled).toBe(false);
  });

  it("leaves a replacement open when the old fork's close request finishes", async () => {
    const close = defer<{ readonly closed: true }>();
    const calls = serveFork(
      () => ({ prompted: true }),
      ({ params: { id } }) => (id === "fork-1" ? close.response : { closed: true }),
    );
    render(<WindowHost />);
    await openFork("/api/spinoffs/fork-1/events");
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Close the spin-off and discard it" }));
    await waitFor(() =>
      expect(calls.some((call) => call.method === "DELETE" && call.path.endsWith("fork-1"))).toBe(
        true,
      ),
    );
    await user.click(screen.getByRole("button", { name: "Spin off from the next excerpt" }));
    await openFork("/api/spinoffs/fork-2/events");
    await act(async () => close.settle({ closed: true }));

    expect(screen.getByText(nextQuote.excerpt)).toBeTruthy();
    await user.type(draft(), "Still here{Enter}");
    await waitFor(() =>
      expect(calls.some((call) => call.path === "/api/spinoffs/fork-2/prompt")).toBe(true),
    );
  });
});
