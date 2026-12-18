import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { InboxGlance } from "./InboxGlance";

describe("the Inbox's glance", () => {
  it("says how many todos need the owner and, of them, how many ask them or failed, as a count reads", () => {
    render(<InboxGlance glance={{ asking: 2, failed: 3, needs: 5 }} vocab={{}} />);
    const line = screen.getByRole("region", { name: "Messages at a glance" });
    expect(line.textContent).toBe("5 todos need you2asking you3failed");
  });

  it("leaves out a class with nothing in it and says when nothing needs the owner", () => {
    render(<InboxGlance glance={{ asking: 0, failed: 0, needs: 0 }} vocab={{}} />);
    expect(screen.getByRole("region", { name: "Messages at a glance" }).textContent).toBe(
      "No todos need you",
    );
  });
});
