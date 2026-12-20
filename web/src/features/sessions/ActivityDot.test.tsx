import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { ActivityDot } from "./ActivityDot";

const VOCAB = snapshotOf(fixture).vocab;

afterEach(cleanup);

const renderTipped = (ui: ReactElement) =>
  render(<TooltipProvider delay={0}>{ui}</TooltipProvider>);

describe("the activity dot", () => {
  it("names its activity to a screen reader and on hover, with what it means", async () => {
    renderTipped(<ActivityDot activity="working" vocab={VOCAB} />);
    await userEvent.hover(screen.getByRole("img", { name: "Session: Working" }));
    expect((await screen.findByRole("tooltip")).textContent).toBe("Session: Working · in a turn");
  });

  it("says the incident's error on hover", async () => {
    renderTipped(<ActivityDot activity="incident" incident="429 rate limited" vocab={VOCAB} />);
    await userEvent.hover(screen.getByRole("img", { name: "Session: Provider incident" }));
    expect((await screen.findByRole("tooltip")).textContent).toContain("429 rate limited");
  });

  it("draws nothing named for a closed ticket, and keeps the slot", () => {
    const { container } = render(<ActivityDot activity={null} vocab={VOCAB} />);
    expect(screen.queryByRole("img")).toBeNull();
    expect(container.firstElementChild?.className).toContain("size-2");
  });
});
