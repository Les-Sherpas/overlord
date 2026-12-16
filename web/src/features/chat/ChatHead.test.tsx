import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ChatNotices, TerminalButton } from "./ChatHead";

describe("the chat head's actions", () => {
  it("draw the Terminal as an icon alone", () => {
    render(<TerminalButton project="/w" session="Lead" />);
    const terminal = screen.getByRole("button", { name: "Open a terminal" });
    expect(terminal.textContent).toBe("");
    expect(terminal.getAttribute("title")).toBe("Terminal");
  });

  it("show the queue's count without a button", () => {
    render(<ChatNotices notLive={false} queued={2} />);
    expect(screen.queryAllByRole("button")).toHaveLength(0);
    expect(screen.getByText("2 queued")).toBeTruthy();
  });
});
