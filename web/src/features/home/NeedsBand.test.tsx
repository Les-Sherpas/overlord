import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { NeedsBand } from "./NeedsBand";

const ROWS = [<li key="a">first ask</li>, <li key="b">second ask</li>];

describe("the needs band on a phone", () => {
  it("starts folded to its first row when asked to, and opens on its control", async () => {
    stubMatchMedia(true);
    render(<NeedsBand folded label="Needs you" line="2 asks" noun="what needs you" rows={ROWS} />);
    expect(screen.getByText("first ask")).toBeTruthy();
    expect(screen.queryByText("second ask")).toBeNull();
    await userEvent.setup().click(screen.getByRole("button", { name: "Show what needs you" }));
    expect(screen.getByText("second ask")).toBeTruthy();
  });
});
