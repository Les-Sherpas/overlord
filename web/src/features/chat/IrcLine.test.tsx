import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { EXCERPT_MAX, excerptOf, IrcLine } from "./IrcLine";

const LONG = `QUESTION: ${"which queue should the retry go through? ".repeat(20)}`;

describe("an IRC message's excerpt", () => {
  it("is its words on one line, whitespace collapsed", () => {
    expect(excerptOf("  [merge] #1 merged\nfrom overlord\n\n\tNext: none.  ")).toBe(
      "[merge] #1 merged from overlord Next: none.",
    );
  });

  it("is cut at the limit with an ellipsis, and a short one is left whole", () => {
    const cut = excerptOf(LONG);
    expect(Array.from(cut)).toHaveLength(EXCERPT_MAX);
    expect(cut.endsWith("…")).toBe(true);
    expect(excerptOf("short")).toBe("short");
  });
});

/** Whether the message's body is out of sight: closed, it stays in the page, hidden until the browser's find reaches it. */
const hidden = (body: HTMLElement) => body.closest("[hidden]") !== null;

describe("an IRC message's line", () => {
  it("is collapsed by default: the direction and the excerpt, never the whole body in view", () => {
    render(<IrcLine peer="BumpyHawking" text={`first line\nsecond line ${LONG}`} />);
    const line = screen.getByRole("button", {
      name: /^Message from BumpyHawking to me: first line/u,
    });
    expect(line.getAttribute("aria-expanded")).toBe("false");
    expect(line.textContent).toMatch(
      /^Message from BumpyHawking to me:BumpyHawking → me: first line second line/u,
    );
    expect(hidden(screen.getByText(/second line/u, { selector: "p" }))).toBe(true);
  });

  it("opens its whole body in place on a click, Enter or Space, and closes it again", async () => {
    const user = userEvent.setup();
    render(<IrcLine peer="overlord" text={"[merge] #1 merged\nfrom overlord"} />);
    const line = screen.getByRole("button", { name: /^Message from overlord to me: /u });

    await user.click(line);
    expect(line.getAttribute("aria-expanded")).toBe("true");
    const body = screen.getByText(/from overlord$/u, { selector: "p" });
    expect(body.textContent).toBe("[merge] #1 merged\nfrom overlord");
    expect(hidden(body)).toBe(false);
    // An opened line says its words once: the excerpt leaves the line.
    expect(line.textContent).not.toMatch(/merged from overlord/u);

    await user.keyboard("{Enter}");
    expect(line.getAttribute("aria-expanded")).toBe("false");
    expect(hidden(body)).toBe(true);

    await user.keyboard(" ");
    expect(line.getAttribute("aria-expanded")).toBe("true");
  });

  it("reads `me → peer` for a message the session sent, so the direction shows at a glance", () => {
    render(<IrcLine outgoing peer="agent 75372" text="done" />);
    const line = screen.getByRole("button", { name: "Message from me to agent 75372: done" });
    expect(line.textContent).toContain("me → agent 75372:");
  });

  it("opens when the browser's find reaches its hidden body", () => {
    render(<IrcLine peer="overlord" text="needle in a haystack" />);
    const line = screen.getByRole("button", { name: /^Message from overlord/u });
    const body = screen.getByText("needle in a haystack", { selector: "p" });
    act(() => {
      body.closest("[hidden]")?.dispatchEvent(new Event("beforematch"));
    });
    expect(line.getAttribute("aria-expanded")).toBe("true");
  });
});
