import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { ChatNotices, TerminalButton } from "./ChatHead";

describe("the chat head's actions", () => {
  it("draw the Terminal as an icon alone, named by a tooltip", async () => {
    render(<TerminalButton project="/w" session="Lead" />);
    const terminal = screen.getByRole("button", { name: "Open a terminal" });
    expect(terminal.textContent).toBe("");
    await userEvent.hover(terminal);
    expect((await screen.findByText("Terminal")).textContent).toBe("Terminal");
  });

  it("show the queue's count without a button", () => {
    render(<ChatNotices notLive={false} queued={2} />);
    expect(screen.queryAllByRole("button")).toHaveLength(0);
    expect(screen.getByText("2 queued")).toBeTruthy();
  });
});
