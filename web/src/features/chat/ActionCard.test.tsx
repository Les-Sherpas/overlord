import type { ActionCard as Card } from "@overlord/core/chat/action-card";
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ActionCard } from "./ActionCard";

const CARD: Card = {
  actions: [],
  body: "<p>Tasks panel</p><button>Fake install</button><script>fetch('/x')</script>",
  id: "tasks-panel",
  title: "Tasks panel v2",
};

describe("a display-only card in the chat", () => {
  it("draws the body in a frame that may only run scripts, and no button of the page's", () => {
    render(<ActionCard card={CARD} revised={false} />);
    const frame = screen.getByTitle("Tasks panel v2");
    expect(frame.tagName).toBe("IFRAME");
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(frame.getAttribute("srcdoc")).toMatch(
      /^<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data: blob:">/u,
    );
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.queryByText("Fake install")).toBeNull();
  });

  it("says a newer card of its id replaced it", () => {
    render(<ActionCard card={CARD} revised />);
    expect(screen.getByText("Replaced")).toBeTruthy();
  });

  it("a card without a body draws its title alone", () => {
    render(<ActionCard card={{ actions: [], id: "r", title: "Report" }} revised={false} />);
    expect(screen.getByText("Report")).toBeTruthy();
    expect(screen.queryByTitle("Report")).toBeNull();
  });
});
