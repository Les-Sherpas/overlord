import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ChatActions } from "./ChatHead";

describe("the chat head's actions", () => {
  it("keep only the Terminal, as an icon alone, beside the queue's count", () => {
    render(<ChatActions notLive={false} project="/w" queued={2} session="Lead" />);
    const terminal = screen.getByRole("button", { name: "Open a terminal" });
    expect(terminal.textContent).toBe("");
    expect(terminal.getAttribute("title")).toBe("Terminal");
    expect(screen.getAllByRole("button")).toHaveLength(1);
    expect(screen.getByText("2 queued")).toBeTruthy();
  });
});
