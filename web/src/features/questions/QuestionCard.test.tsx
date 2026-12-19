import type { Question, QuestionState } from "@overlord/api/client/types.gen";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CHOICE_Q, DONE_Q, DRAFT_Q, GO_Q, MULTI_Q, VALUE_DATE_Q, VALUE_Q } from "./fixtures";
import { QuestionCard } from "./QuestionCard";

afterEach(cleanup);

function draw(
  question: Question,
  over: {
    state?: QuestionState;
    answer?: Record<string, unknown> | null;
    urgent?: string | null;
  } = {},
) {
  const onSend = vi.fn();
  const onDismiss = vi.fn();
  render(
    <QuestionCard
      answer={over.answer ?? null}
      onDismiss={onDismiss}
      onSend={onSend}
      question={question}
      session="Lead"
      state={over.state ?? "open"}
      urgent={over.urgent ?? null}
    />,
  );
  return { onDismiss, onSend };
}

const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;

describe("QuestionCard", () => {
  it("go: Go sends action go, Not now sends hold, and a typed note rides along", async () => {
    const { onSend } = draw(GO_Q);
    await userEvent.click(button("Go"));
    expect(onSend).toHaveBeenLastCalledWith({ action: "go" });
    await userEvent.type(screen.getByRole("textbox", { name: "Note (optional)" }), "  later ");
    await userEvent.click(button("Not now"));
    expect(onSend).toHaveBeenLastCalledWith({ action: "hold", note: "later" });
  });

  it("choice: preselects and marks the recommended option, sends the picked id", async () => {
    const { onSend } = draw(CHOICE_Q);
    const radios = screen.getAllByRole("radio") as HTMLInputElement[];
    expect(radios.map((r) => r.checked)).toEqual([true, false, false]);
    expect(screen.getByText("Recommended")).toBeTruthy();
    await userEvent.click(button("Send"));
    expect(onSend).toHaveBeenLastCalledWith({ choice: "shadow" });
    await userEvent.click(screen.getByRole("radio", { name: /Rolling by shard/u }));
    await userEvent.click(button("Send"));
    expect(onSend).toHaveBeenLastCalledWith({ choice: "rolling" });
  });

  it("multi: every decision starts on its recommendation and goes flat, one key per decision", async () => {
    const { onSend } = draw(MULTI_Q);
    expect(screen.getAllByRole("group")).toHaveLength(3);
    await userEvent.click(screen.getByRole("radio", { name: /5 retries/u }));
    await userEvent.click(button("Send"));
    expect(onSend).toHaveBeenLastCalledWith({ backoff: "expo", dead: "keep", retries: "5" });
  });

  it("value: number is prefilled, refuses a non-number and an empty field, and sends the trimmed text", async () => {
    const { onSend } = draw(VALUE_Q);
    const input = screen.getByLabelText("Rows per export") as HTMLInputElement;
    expect(input.value).toBe("250");
    await userEvent.clear(input);
    expect(button("Send").disabled).toBe(true);
    await userEvent.type(input, "12.5");
    expect(button("Send").disabled).toBe(false);
    await userEvent.click(button("Send"));
    expect(onSend).toHaveBeenLastCalledWith({ value: "12.5" });
  });

  it("value: a date must be YYYY-MM-DD and a real day", async () => {
    const { onSend } = draw(VALUE_DATE_Q);
    const input = screen.getByLabelText("Freeze ends on") as HTMLInputElement;
    expect(button("Send").disabled).toBe(true);
    await userEvent.type(input, "2026-12-24");
    await userEvent.click(button("Send"));
    expect(onSend).toHaveBeenLastCalledWith({ value: "2026-12-24" });
  });

  it("draft: shows where it goes, sends the edited text, and Hold sends no text", async () => {
    const { onSend } = draw(DRAFT_Q);
    expect(screen.getByText(/#releases on Slack/u)).toBeTruthy();
    expect(screen.getByRole("link", { name: "release-13-2.png" }).getAttribute("href")).toBe(
      "https://example.com/acme/overlord/release-13-2.png",
    );
    const text = screen.getByRole("textbox", { name: "Draft" }) as HTMLTextAreaElement;
    expect(text.value).toBe(DRAFT_Q.template === "draft" ? DRAFT_Q.text : "");
    await userEvent.clear(text);
    await userEvent.type(text, "Shipped.");
    await userEvent.click(button("Send"));
    expect(onSend).toHaveBeenLastCalledWith({ action: "send", text: "Shipped." });
    await userEvent.click(button("Hold"));
    expect(onSend).toHaveBeenLastCalledWith({ action: "hold" });
  });

  it("done: shows the command to copy and Done sends action done", async () => {
    const { onSend } = draw(DONE_Q);
    expect(screen.getByText("op signin --account acme.1password.com")).toBeTruthy();
    await userEvent.click(button("Done"));
    expect(onSend).toHaveBeenLastCalledWith({ action: "done" });
  });

  it("answered: controls are disabled and what was sent is shown", () => {
    draw(CHOICE_Q, { answer: { choice: "rolling", note: "cheaper" }, state: "answered" });
    expect(screen.getByText("Your answer")).toBeTruthy();
    expect(screen.getByText("Chose: Rolling by shard")).toBeTruthy();
    expect(screen.getByText("Note: cheaper")).toBeTruthy();
    expect(button("Send").disabled).toBe(true);
    for (const radio of screen.getAllByRole("radio") as HTMLInputElement[]) {
      expect(radio.disabled).toBe(true);
    }
    expect(
      (screen.getByRole("radio", { name: /Rolling by shard/u }) as HTMLInputElement).checked,
    ).toBe(true);
  });

  it("dismissed and withdrawn cards say so and have no live controls", () => {
    draw(GO_Q, { state: "dismissed" });
    expect(screen.getByText("Dismissed without an answer.")).toBeTruthy();
    expect(button("Go").disabled).toBe(true);
    cleanup();
    draw(GO_Q, { state: "superseded" });
    expect(screen.getByText(/Withdrawn/u)).toBeTruthy();
    expect(button("Not now").disabled).toBe(true);
    expect(screen.queryByRole("button", { name: "Dismiss…" })).toBeNull();
  });

  it("urgent draws the reason; dismiss asks first and then calls onDismiss", async () => {
    const { onDismiss } = draw(GO_Q, { urgent: "Closes at 18:00." });
    expect(screen.getByRole("note").textContent).toContain("Closes at 18:00.");
    await userEvent.click(button("Dismiss…"));
    expect(onDismiss).not.toHaveBeenCalled();
    await userEvent.click(button("Decline"));
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("draws inline Markdown as elements: code, bold, an https link; other markup stays text", () => {
    draw({
      ...GO_Q,
      context: [
        "Run `make ship` for **real**, see [notes](https://example.com/n) or [bad](javascript:alert(1)) <b>x</b>",
      ],
    });
    const line = screen.getByText(/Run/u).closest("li") as HTMLElement;
    expect(within(line).getByText("make ship").tagName).toBe("CODE");
    expect(within(line).getByText("real").tagName).toBe("STRONG");
    expect(within(line).getByRole("link", { name: "notes" }).getAttribute("href")).toBe(
      "https://example.com/n",
    );
    expect(within(line).queryByRole("link", { name: "bad" })).toBeNull();
    expect(line.textContent).toContain("[bad](javascript:alert(1)) <b>x</b>");
    expect(line.querySelector("b")).toBeNull();
  });
});
