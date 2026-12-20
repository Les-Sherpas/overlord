import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { TooltipProvider } from "./Tooltip";
import { When } from "./When";

describe("When", () => {
  it("puts the date of a day before today in a part of its own, so a narrow event line can leave it out; today has none", async () => {
    const now = Date.now();
    render(
      <TooltipProvider delay={0}>
        <When at={now - 3 * 86_400_000} />
      </TooltipProvider>,
    );
    const before = document.querySelector("time");
    expect(before?.querySelector("[data-day]")?.textContent).toMatch(/\d/u);
    if (before === null) {
      throw new Error("no <time> drawn");
    }
    await userEvent.hover(before);
    expect((await screen.findByRole("tooltip")).textContent).toMatch(/\d/u);
    cleanup();
    render(<When at={now} />);
    expect(document.querySelector("time [data-day]")).toBeNull();
  });
});
