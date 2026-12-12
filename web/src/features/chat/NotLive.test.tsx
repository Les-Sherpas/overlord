import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { NotLive } from "./NotLive";

describe("NotLive", () => {
  it("says on a tap what a stream that is down means, where a phone has no tooltip", async () => {
    render(<NotLive />);
    await userEvent.click(screen.getByRole("button", { name: "Not live" }));
    expect((await screen.findByText(/may be behind what the session said/u)).textContent).toContain(
      "keeps trying to reconnect on its own",
    );
  });
});
