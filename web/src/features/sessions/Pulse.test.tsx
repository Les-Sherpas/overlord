import type { Pulse as PulseTally } from "@overlord/core/sessions/attention";
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { Pulse } from "./Pulse";

afterEach(cleanup);

const NONE: PulseTally = { asking: 0, down: 0, open: 0, stuck: 0, working: 0 };

describe("the Tasks pulse", () => {
  it("counts only the classes that have a member, and names how many tasks are open", () => {
    render(<Pulse pulse={{ asking: 1, down: 0, open: 5, stuck: 2, working: 2 }} vocab={{}} />);
    const pulse = screen.getByRole("region");
    expect(within(pulse).getByText("5 open tasks")).toBeTruthy();
    const items = within(pulse).getAllByRole("listitem");
    expect(items.map((i) => i.textContent)).toEqual(["2stuck", "1asking you", "2working"]);
    expect(within(pulse).queryByText("nothing is stuck")).toBeNull();
  });

  it("says nothing is stuck, in plain words, when open tasks only work", () => {
    render(<Pulse pulse={{ ...NONE, open: 2, working: 2 }} vocab={{}} />);
    expect(screen.getByText("nothing is stuck")).toBeTruthy();
  });

  it("says nothing of it when no task is open", () => {
    render(<Pulse pulse={NONE} vocab={{}} />);
    expect(screen.queryByText("nothing is stuck")).toBeNull();
  });
});
