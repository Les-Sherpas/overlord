import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "./collapsible";

function Fold({ defaultOpen = false }: { readonly defaultOpen?: boolean }) {
  return (
    <Collapsible defaultOpen={defaultOpen}>
      <CollapsibleTrigger>Steps</CollapsibleTrigger>
      <CollapsibleContent>Run migrations</CollapsibleContent>
    </Collapsible>
  );
}

describe("a fold", () => {
  it("opens and closes on a click, saying so on its trigger", async () => {
    const user = userEvent.setup();
    render(<Fold />);
    const trigger = screen.getByRole("button", { name: "Steps" });
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Run migrations")).toBeNull();

    await user.click(trigger);
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("Run migrations").closest("[hidden]")).toBeNull();
    expect(trigger.getAttribute("aria-controls")).toBe(screen.getByText("Run migrations").id);

    await user.click(trigger);
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Run migrations")).toBeNull();
  });

  it("opens and closes from the keyboard", async () => {
    const user = userEvent.setup();
    render(<Fold />);
    await user.tab();
    const trigger = screen.getByRole("button", { name: "Steps" });
    expect(document.activeElement).toBe(trigger);

    await user.keyboard("{Enter}");
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("Run migrations").closest("[hidden]")).toBeNull();

    await user.keyboard(" ");
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Run migrations")).toBeNull();
  });

  it("opens at once for a reader who asked for less motion", () => {
    stubMatchMedia(true);
    render(<Fold defaultOpen={true} />);
    expect(getComputedStyle(screen.getByText("Run migrations")).transitionDuration).toBe("0s");
  });
});
