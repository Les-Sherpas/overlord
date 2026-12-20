import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { StatusBadge } from "./StatusBadge";

const VOCAB = snapshotOf(fixture).vocab;

afterEach(cleanup);

const renderTipped = (ui: ReactElement) =>
  render(<TooltipProvider delay={0}>{ui}</TooltipProvider>);

describe("a status badge", () => {
  it("says the owner's word, the runtime's only on hover", async () => {
    renderTipped(<StatusBadge status="between" vocab={VOCAB} />);
    expect(screen.queryByRole("tooltip")).toBeNull();
    await userEvent.hover(screen.getByText("Waiting"));
    expect((await screen.findByRole("tooltip")).textContent).toBe(
      "Waiting · between turns: still assigned, no turn running now",
    );
  });

  it("draws idle with its word", async () => {
    renderTipped(<StatusBadge status="idle" vocab={VOCAB} />);
    const word = screen.getByText("Idle");
    expect(word.closest("[data-slot=badge]")?.textContent).toBe("Idle");
    await userEvent.hover(word);
    expect((await screen.findByRole("tooltip")).textContent).toBe("Idle");
  });

  it("carries no tooltip where a tap explains it, its word still read", async () => {
    renderTipped(<StatusBadge explained narrow status="between" vocab={VOCAB} />);
    await userEvent.hover(screen.getByText("Waiting"));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(screen.queryByRole("tooltip")).toBeNull();
  });
});
