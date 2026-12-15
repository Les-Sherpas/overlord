import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { PendingDock } from "./PendingDock";

const CONTENT = <p>The approval's whole command</p>;

describe("PendingDock", () => {
  it("on a phone is one bar with the count, and its items stay out of the page until it is tapped", async () => {
    stubMatchMedia(true);
    render(
      <PendingDock count={5} line="2 asks · Ann stalled · 2 approvals">
        {CONTENT}
      </PendingDock>,
    );
    const bar = screen.getByRole("button", { name: /^Needs you: 2 asks/u });
    expect(bar.textContent).toContain("5");
    expect(screen.queryByText("The approval's whole command")).toBeNull();
    await userEvent.click(bar);
    const sheet = await screen.findByRole("dialog");
    expect(within(sheet).getByText("The approval's whole command")).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByText("The approval's whole command")).toBeNull();
  });

  it("on a phone draws nothing while nothing waits", () => {
    stubMatchMedia(true);
    const { container } = render(
      <PendingDock count={0} line="">
        {CONTENT}
      </PendingDock>,
    );
    expect(container.textContent).toBe("");
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("at the desk draws the items in place, no bar", () => {
    stubMatchMedia(false);
    render(
      <PendingDock count={5} line="whatever">
        {CONTENT}
      </PendingDock>,
    );
    expect(screen.getByText("The approval's whole command")).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });
});
