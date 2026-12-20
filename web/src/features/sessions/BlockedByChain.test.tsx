import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { BlockedByChain } from "./BlockedByChain";

afterEach(cleanup);

describe("the blocked-by chain under a row's status", () => {
  it("names the slot it waits behind, its ticket and how long it has had no pull request", () => {
    render(
      <BlockedByChain
        chain={[{ reason: "no PR for 3h 10m", slot: 959, slug: "recordings-to-gcs" }]}
      />,
    );
    expect(screen.getByText("behind #959 (recordings-to-gcs: no PR for 3h 10m)")).toBeTruthy();
  });

  it("lists a longer chain nearest first", () => {
    const { container } = render(
      <BlockedByChain
        chain={[
          { reason: "ready, not merged yet", slot: 964, slug: "fix-one" },
          { reason: "no PR for 3h 10m", slot: 959, slug: "recordings-to-gcs" },
        ]}
      />,
    );
    expect(container.textContent).toBe(
      "behind #964 (fix-one: ready, not merged yet), #959 (recordings-to-gcs: no PR for 3h 10m)",
    );
  });

  it("shows nothing for a row whose slot waits behind no slot", () => {
    const empty = render(<BlockedByChain chain={[]} />);
    expect(empty.container.textContent).toBe("");
    const absent = render(<BlockedByChain chain={undefined} />);
    expect(absent.container.textContent).toBe("");
  });
});
