import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { RouteChooser } from "./RouteControl";

describe("the phone's route chooser", () => {
  it("draws nothing while idle, when a new turn is the only destination", () => {
    const { container } = render(
      <RouteChooser busy={false} disabled={false} onChange={vi.fn()} value={null} />,
    );
    expect(container.textContent).toBe("");
  });

  it("names the checked destination and changes it from its sheet", async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    render(<RouteChooser busy disabled={false} onChange={onChange} value={null} />);
    await user.click(screen.getByRole("button", { name: "Where this message goes: Steer" }));
    await user.click(await screen.findByRole("menuitemradio", { name: /^Queue/u }));
    expect(onChange).toHaveBeenCalledWith("queue");
    // The sheet's scrim would eat the next tap, Send's: a pick closes it.
    await waitFor(() => expect(screen.queryByRole("menuitemradio")).toBeNull());
  });
});
