import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { StatusBadge } from "./StatusBadge";

const VOCAB = snapshotOf(fixture).vocab;

afterEach(cleanup);

describe("a status badge", () => {
  it("says the owner's word, the runtime's only on hover", () => {
    render(<StatusBadge status="between" vocab={VOCAB} wordy />);
    expect(screen.getByText("Waiting").closest("[title]")?.getAttribute("title")).toBe(
      "Waiting · between turns: still assigned, no turn running now",
    );
  });

  it("draws idle with its word", () => {
    render(<StatusBadge status="idle" vocab={VOCAB} />);
    expect(screen.getByTitle("Idle").textContent).toBe("Idle");
  });

  it("carries no tooltip where a tap explains it, its word still read", () => {
    render(<StatusBadge explained narrow status="between" vocab={VOCAB} />);
    expect(screen.getByText("Waiting").closest("[title]")).toBeNull();
  });
});
