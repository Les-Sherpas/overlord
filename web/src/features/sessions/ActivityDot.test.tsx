import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ActivityDot } from "./ActivityDot";

const VOCAB = snapshotOf(fixture).vocab;

afterEach(cleanup);

describe("the activity dot", () => {
  it("names its activity to a screen reader and on hover, with what it means", () => {
    render(<ActivityDot activity="working" vocab={VOCAB} />);
    const dot = screen.getByRole("img", { name: "Session: Working" });
    expect(dot.getAttribute("title")).toBe("Session: Working · in a turn");
  });

  it("says the incident's error on hover", () => {
    render(<ActivityDot activity="incident" incident="429 rate limited" vocab={VOCAB} />);
    expect(screen.getByRole("img", { name: "Session: Provider incident" }).title).toContain(
      "429 rate limited",
    );
  });

  it("draws nothing named for a closed ticket, and keeps the slot", () => {
    const { container } = render(<ActivityDot activity={null} vocab={VOCAB} />);
    expect(screen.queryByRole("img")).toBeNull();
    expect(container.firstElementChild?.className).toContain("size-2");
  });
});
